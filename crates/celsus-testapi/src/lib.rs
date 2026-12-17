//! A stand-in for a model provider that speaks the OpenAI protocol.
//!
//! It answers `POST /v1/chat/completions` and `GET /v1/models` the way such a provider does, so that Celsus can
//! be tried end to end without an account, a key or a network. It translates nothing: a translation request is
//! answered with the same text, its vowels given accents ("A page of the book" becomes "Á págé óf thé bóók"),
//! which is enough to see on the page what was replaced and that it still fits.
//!
//! It is made to be safe to run on a phone or a laptop:
//!
//! - it listens on this machine alone unless told otherwise, and speaks plain HTTP, so it is not for a network
//!   anyone else is on;
//! - every request needs the token it was started with, compared in constant time;
//! - a request is read with limits on its size and on how long it may take, and only a few are served at once;
//! - it keeps nothing and prints nothing of what it is sent.
//!
//! The model named in a request chooses how it behaves, to try what the app does when things go wrong:
//! [`MODEL`] answers, [`MODEL_NO_CREDIT`] says the account is out of credit, and [`MODEL_BUSY`] turns away
//! every other request with "too many requests".

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use serde_json::{Value, json};

/// The model that answers every request.
pub const MODEL: &str = "celsus-test";
/// The model whose account has run out of credit.
pub const MODEL_NO_CREDIT: &str = "celsus-test-no-credit";
/// The model that is busy every other time it is asked.
pub const MODEL_BUSY: &str = "celsus-test-busy";

/// The most a request's headers may take, in bytes.
const MAX_HEAD: usize = 16 * 1024;
/// The most a request's body may take, in bytes. A batch of a book's text is a few thousand characters.
const MAX_BODY: usize = 4 * 1024 * 1024;
/// How long a request may take to arrive, and its answer to leave.
const PATIENCE: Duration = Duration::from_secs(15);
/// Requests served at the same time; one more is turned away.
const AT_ONCE: usize = 16;

/// A running server. It stops when this is dropped.
pub struct Server {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    served: Arc<AtomicU64>,
}

impl Server {
    /// Listen on `listen` and answer requests that carry `token`. Port 0 takes any free port.
    pub fn start(listen: SocketAddr, token: &str) -> io::Result<Server> {
        if token.len() < 16 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the token must be at least 16 characters",
            ));
        }
        let listener = TcpListener::bind(listen)?;
        let addr = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let served = Arc::new(AtomicU64::new(0));
        let busy = Arc::new(AtomicUsize::new(0));
        let token: Arc<str> = token.into();
        let (stopped, count) = (stop.clone(), served.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                if stopped.load(Ordering::Relaxed) {
                    break;
                }
                let Ok(stream) = stream else { continue };
                if busy.fetch_add(1, Ordering::SeqCst) >= AT_ONCE {
                    busy.fetch_sub(1, Ordering::SeqCst);
                    let _ = refuse(stream);
                    continue;
                }
                let (token, busy, count) = (token.clone(), busy.clone(), count.clone());
                std::thread::spawn(move || {
                    let _ = serve(stream, &token, &count);
                    busy.fetch_sub(1, Ordering::SeqCst);
                });
            }
        });
        Ok(Server { addr, stop, served })
    }

    /// Where it listens.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// The address a client is given, ending in `/v1`.
    pub fn base_url(&self) -> String {
        format!("http://{}/v1", self.addr)
    }

    /// How many requests carried the right token and were answered, errors asked for by the model's name
    /// included.
    pub fn served(&self) -> u64 {
        self.served.load(Ordering::Relaxed)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // The listener is waiting for a connection; this one lets it see that it should stop.
        let mut to = self.addr;
        if to.ip().is_unspecified() {
            to.set_ip(std::net::Ipv4Addr::LOCALHOST.into());
        }
        let _ = TcpStream::connect_timeout(&to, Duration::from_secs(1));
    }
}

/// A token nobody can guess, for a server started without one.
pub fn random_token() -> io::Result<String> {
    let mut bytes = [0u8; 24];
    getrandom::fill(&mut bytes).map_err(|e| io::Error::other(e.to_string()))?;
    Ok(bytes.iter().fold("test-".to_owned(), |mut s, b| {
        s.push_str(&format!("{b:02x}"));
        s
    }))
}

/// `text` as this server "translates" it: the same words with accents on their vowels. Tags such as `<i>` and
/// everything that is not a plain vowel stay as they are, so numbers, formulas and line breaks are kept.
pub fn pseudo(text: &str) -> String {
    let mut in_tag = false;
    text.chars()
        .map(|c| {
            match c {
                '<' => in_tag = true,
                '>' => in_tag = false,
                _ => {}
            }
            if in_tag {
                return c;
            }
            match c {
                'a' => 'á',
                'e' => 'é',
                'i' => 'í',
                'o' => 'ó',
                'u' => 'ú',
                'A' => 'Á',
                'E' => 'É',
                'I' => 'Í',
                'O' => 'Ó',
                'U' => 'Ú',
                _ => c,
            }
        })
        .collect()
}

/// Whether two strings are the same, taking the same time whatever they hold.
fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut differ = a.len() ^ b.len();
    for i in 0..a.len().max(b.len()) {
        differ |= usize::from(a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(0));
    }
    differ == 0
}

struct Request {
    method: String,
    path: String,
    token: Option<String>,
    body: Vec<u8>,
}

/// Why a request could not be read: the status and the words to answer with.
type Unreadable = (u16, &'static str);

fn read_request(stream: &TcpStream) -> io::Result<Result<Request, Unreadable>> {
    let mut reader = BufReader::new(stream.take((MAX_HEAD + MAX_BODY) as u64));
    let mut head = 0;
    let mut line = String::new();
    let mut next = |line: &mut String, head: &mut usize| -> io::Result<bool> {
        line.clear();
        let n = reader
            .by_ref()
            .take((MAX_HEAD - *head + 1) as u64)
            .read_line(line)?;
        *head += n;
        Ok(n > 0 && *head <= MAX_HEAD && line.ends_with('\n'))
    };
    if !next(&mut line, &mut head)? {
        return Ok(Err((400, "the request could not be read")));
    }
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("").to_owned();
    let path = parts.next().unwrap_or("").to_owned();
    let (mut token, mut length, mut chunked) = (None, 0usize, false);
    loop {
        if !next(&mut line, &mut head)? {
            return Ok(Err((431, "the request's headers are too long")));
        }
        let header = line.trim_end();
        if header.is_empty() {
            break;
        }
        let Some((name, value)) = header.split_once(':') else {
            return Ok(Err((400, "the request could not be read")));
        };
        let value = value.trim();
        if name.eq_ignore_ascii_case("content-length") {
            match value.parse() {
                Ok(n) => length = n,
                Err(_) => return Ok(Err((400, "the request could not be read"))),
            }
        } else if name.eq_ignore_ascii_case("transfer-encoding") {
            chunked = true;
        } else if name.eq_ignore_ascii_case("authorization") {
            token = value
                .split_once(' ')
                .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
                .map(|(_, t)| t.trim().to_owned());
        }
    }
    if chunked {
        return Ok(Err((411, "send the request with a Content-Length")));
    }
    if length > MAX_BODY {
        return Ok(Err((413, "the request is too large")));
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    Ok(Ok(Request {
        method,
        path,
        token,
        body,
    }))
}

fn write(
    mut stream: &TcpStream,
    status: u16,
    extra: &[(&str, String)],
    body: &Value,
) -> io::Result<()> {
    let body = body.to_string();
    let mut head = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n",
        reason(status),
        body.len()
    );
    for (name, value) in extra {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    stream.write_all(body.as_bytes())?;
    stream.flush()
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        402 => "Payment Required",
        404 => "Not Found",
        405 => "Method Not Allowed",
        411 => "Length Required",
        413 => "Content Too Large",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        503 => "Service Unavailable",
        _ => "Error",
    }
}

/// An error the way OpenAI words one.
fn error(message: &str, kind: &str, code: &str) -> Value {
    json!({"error": {"message": message, "type": kind, "param": null, "code": code}})
}

fn refuse(stream: TcpStream) -> io::Result<()> {
    stream.set_write_timeout(Some(PATIENCE))?;
    write(
        &stream,
        503,
        &[("Retry-After", "1".into())],
        &error("the test server is busy", "server_error", "overloaded"),
    )
}

fn serve(stream: TcpStream, token: &str, served: &AtomicU64) -> io::Result<()> {
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    let request = match read_request(&stream)? {
        Ok(request) => request,
        Err((status, why)) => {
            return write(
                &stream,
                status,
                &[],
                &error(why, "invalid_request_error", "unreadable"),
            );
        }
    };
    // The token is looked at before anything else in the request is.
    if !request.token.as_deref().is_some_and(|t| same(t, token)) {
        return write(
            &stream,
            401,
            &[("WWW-Authenticate", "Bearer".into())],
            &error(
                "Incorrect API key provided.",
                "invalid_request_error",
                "invalid_api_key",
            ),
        );
    }
    let count = served.fetch_add(1, Ordering::Relaxed) + 1;
    let path = request.path.split('?').next().unwrap_or("");
    let (status, extra, body) = match (request.method.as_str(), path) {
        ("GET", "/v1/models") => (200, Vec::new(), models()),
        ("POST", "/v1/chat/completions") => chat(&request.body, count),
        (_, "/v1/models" | "/v1/chat/completions") => (
            405,
            Vec::new(),
            error(
                "That method is not allowed here.",
                "invalid_request_error",
                "method_not_allowed",
            ),
        ),
        _ => (
            404,
            Vec::new(),
            error(
                "The test server has no such address.",
                "invalid_request_error",
                "not_found",
            ),
        ),
    };
    write(&stream, status, &extra, &body)
}

fn models() -> Value {
    let model = |id: &str| json!({"id": id, "object": "model", "created": 0, "owned_by": "celsus"});
    json!({"object": "list", "data": [model(MODEL), model(MODEL_NO_CREDIT), model(MODEL_BUSY)]})
}

type Answer = (u16, Vec<(&'static str, String)>, Value);

fn chat(body: &[u8], count: u64) -> Answer {
    let bad = |why: &str| {
        (
            400,
            Vec::new(),
            error(why, "invalid_request_error", "invalid_body"),
        )
    };
    let Ok(body) = serde_json::from_slice::<Value>(body) else {
        return bad("The request body is not JSON.");
    };
    let Some(messages) = body["messages"].as_array() else {
        return bad("The request has no messages.");
    };
    if body["stream"].as_bool() == Some(true) {
        return bad("The test server does not stream its answers.");
    }
    let model = body["model"].as_str().unwrap_or("");
    match model {
        MODEL => {}
        MODEL_NO_CREDIT => {
            return (
                402,
                Vec::new(),
                error(
                    "You exceeded your current quota, please check your plan and billing details.",
                    "insufficient_quota",
                    "insufficient_quota",
                ),
            );
        }
        MODEL_BUSY if count % 2 == 1 => {
            return (
                429,
                vec![("Retry-After", "1".into())],
                error(
                    "Rate limit reached. Please try again in 1s.",
                    "rate_limit_error",
                    "rate_limit_exceeded",
                ),
            );
        }
        MODEL_BUSY => {}
        _ => {
            return (
                404,
                Vec::new(),
                error(
                    "The model does not exist.",
                    "invalid_request_error",
                    "model_not_found",
                ),
            );
        }
    }
    // What a content field says, whether it is a string or a list of parts.
    let said = |message: &Value| -> String {
        match &message["content"] {
            Value::String(s) => s.clone(),
            Value::Array(parts) => parts
                .iter()
                .filter_map(|p| p["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n"),
            _ => String::new(),
        }
    };
    let asked = messages
        .iter()
        .rev()
        .find(|m| m["role"] == "user")
        .map(said)
        .unwrap_or_default();
    let prompt_chars: usize = messages.iter().map(|m| said(m).chars().count()).sum();
    let content = answer(&asked);
    let (prompt_tokens, completion_tokens) = (
        prompt_chars.div_ceil(4),
        content.chars().count().div_ceil(4),
    );
    (
        200,
        Vec::new(),
        json!({
            "id": format!("chatcmpl-test-{count}"),
            "object": "chat.completion",
            "created": 0,
            "model": model,
            "choices": [{
                "index": 0,
                "message": {"role": "assistant", "content": content},
                "finish_reason": "stop",
            }],
            "usage": {
                "prompt_tokens": prompt_tokens,
                "completion_tokens": completion_tokens,
                "total_tokens": prompt_tokens + completion_tokens,
            },
        }),
    )
}

/// What the model says to `asked`. A request to translate blocks (`{"blocks": [{"id", "text"}]}`, as Celsus
/// sends it) is answered block by block; anything else gets a sentence saying what this is.
fn answer(asked: &str) -> String {
    let blocks = serde_json::from_str::<Value>(asked)
        .ok()
        .and_then(|v| v["blocks"].as_array().cloned());
    let Some(blocks) = blocks else {
        return "This is the Celsus test server. It gives no real answers.".into();
    };
    let translations: Vec<Value> = blocks
        .iter()
        .map(|b| json!({"id": b["id"], "text": pseudo(b["text"].as_str().unwrap_or(""))}))
        .collect();
    json!({"translations": translations}).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use celsus_core::provider::OpenAiCompatible;
    use celsus_core::translate::{TranslateError, TranslationRequest, Translator};
    use celsus_core::{BlockId, Language};

    const TOKEN: &str = "a-token-for-the-tests";

    fn server() -> Server {
        Server::start("127.0.0.1:0".parse().unwrap(), TOKEN).unwrap()
    }

    fn request(texts: &[&str]) -> TranslationRequest {
        TranslationRequest {
            source_language: None,
            target_language: "tr".parse::<Language>().unwrap(),
            book: Default::default(),
            previous_text: String::new(),
            next_text: String::new(),
            blocks: texts
                .iter()
                .enumerate()
                .map(|(i, t)| (BlockId(format!("p1-b{i}")), (*t).to_owned()))
                .collect(),
            feedback: Vec::new(),
            limits: Default::default(),
        }
    }

    /// Send raw bytes and read the whole answer.
    fn raw(server: &Server, bytes: &[u8]) -> String {
        let mut stream = TcpStream::connect(server.addr()).unwrap();
        stream.write_all(bytes).unwrap();
        let mut answer = String::new();
        let _ = stream.read_to_string(&mut answer);
        answer
    }

    #[test]
    fn celsus_gets_a_translation_for_every_block() {
        let server = server();
        let provider = OpenAiCompatible::new(server.base_url(), Some(TOKEN.into()), MODEL);
        let (texts, usage) = provider
            .translate(&request(&[
                "A page of the book",
                "Costs 12 <i>euro</i>\nor 13",
            ]))
            .unwrap();
        assert_eq!(texts, ["Á págé óf thé bóók", "Cósts 12 <i>éúró</i>\nór 13"]);
        assert!(usage.prompt_tokens > 0 && usage.completion_tokens > 0);
        assert_eq!(server.served(), 1);
        // What it answers passes the checks a real translation has to pass.
        assert!(celsus_core::translate::check("A page of the book", &texts[0]).is_empty());
        assert!(provider.list_models().unwrap().contains(&MODEL.to_owned()));
    }

    #[test]
    fn a_wrong_or_missing_token_is_refused() {
        let server = server();
        for key in [
            Some("a-token-for-the-testz".to_owned()),
            Some("x".into()),
            None,
        ] {
            let provider = OpenAiCompatible::new(server.base_url(), key, MODEL);
            let err = provider.translate(&request(&["A page"])).unwrap_err();
            assert!(
                matches!(&err, TranslateError::Fatal(why) if why.contains("401")),
                "{err}"
            );
        }
        assert_eq!(server.served(), 0);
    }

    #[test]
    fn the_model_named_chooses_what_goes_wrong() {
        let server = server();
        let ask = |model: &str| {
            OpenAiCompatible::new(server.base_url(), Some(TOKEN.into()), model)
                .translate(&request(&["A page"]))
        };
        assert!(celsus_core::provider::is_out_of_credit(
            &ask(MODEL_NO_CREDIT).unwrap_err()
        ));
        assert!(
            matches!(ask("gpt-none").unwrap_err(), TranslateError::Fatal(why) if why.contains("404"))
        );
        // Busy the first time, with how long to wait; there the second time.
        assert!(matches!(
            ask(MODEL_BUSY).unwrap_err(),
            TranslateError::RateLimited {
                retry_after_secs: 1
            }
        ));
        assert_eq!(ask(MODEL_BUSY).unwrap().0, ["Á págé"]);
    }

    #[test]
    fn requests_that_are_too_large_or_malformed_are_turned_away() {
        let server = server();
        let auth = format!("Authorization: Bearer {TOKEN}\r\n");
        let huge = format!(
            "POST /v1/chat/completions HTTP/1.1\r\n{auth}Content-Length: {}\r\n\r\n",
            MAX_BODY + 1
        );
        assert!(raw(&server, huge.as_bytes()).starts_with("HTTP/1.1 413"));
        let long = format!(
            "GET /v1/models HTTP/1.1\r\nX-Long: {}\r\n\r\n",
            "a".repeat(MAX_HEAD)
        );
        assert!(raw(&server, long.as_bytes()).starts_with("HTTP/1.1 431"));
        let chunked = format!(
            "POST /v1/chat/completions HTTP/1.1\r\n{auth}Transfer-Encoding: chunked\r\n\r\n"
        );
        assert!(raw(&server, chunked.as_bytes()).starts_with("HTTP/1.1 411"));
        let not_json =
            format!("POST /v1/chat/completions HTTP/1.1\r\n{auth}Content-Length: 3\r\n\r\nabc");
        assert!(raw(&server, not_json.as_bytes()).starts_with("HTTP/1.1 400"));
        let elsewhere = format!("GET /v1/files HTTP/1.1\r\n{auth}\r\n");
        assert!(raw(&server, elsewhere.as_bytes()).starts_with("HTTP/1.1 404"));
        // Without the token, nothing is said about what exists.
        assert!(raw(&server, b"GET /v1/files HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 401"));
    }

    #[test]
    fn a_short_token_is_not_accepted() {
        assert!(Server::start("127.0.0.1:0".parse().unwrap(), "short").is_err());
        assert!(random_token().unwrap().len() >= 32);
        assert_ne!(random_token().unwrap(), random_token().unwrap());
    }

    #[test]
    fn tokens_are_compared_whole() {
        assert!(same("abc", "abc"));
        assert!(!same("abc", "abd"));
        assert!(!same("abc", "abcd"));
        assert!(!same("", "a"));
    }
}
