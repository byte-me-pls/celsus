//! Run the test server from a terminal: `cargo run -p celsus-testapi`.

use std::net::SocketAddr;
use std::process::ExitCode;

use celsus_testapi::{MODEL, MODEL_BUSY, MODEL_NO_CREDIT, Server, random_token};

const USAGE: &str = "\
A stand-in for an OpenAI-compatible provider, to try Celsus against. It translates nothing: it gives the text
back with accents on its vowels.

  celsus-testapi [--listen ADDRESS] [--token TOKEN]

  --listen ADDRESS   where to listen (default 127.0.0.1:8787, this computer alone)
  --token TOKEN      the key clients must send, at least 16 characters (default: a new random one).
                     It can also be given in CELSUS_TESTAPI_TOKEN, which keeps it out of the list of
                     running programs.";

fn main() -> ExitCode {
    let mut listen: SocketAddr = "127.0.0.1:8787".parse().expect("an address");
    let mut token = std::env::var("CELSUS_TESTAPI_TOKEN")
        .ok()
        .filter(|t| !t.is_empty());
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match (arg.as_str(), args.next()) {
            ("--listen", Some(value)) => match value.parse() {
                Ok(addr) => listen = addr,
                Err(_) => {
                    eprintln!("{value} is not an address such as 127.0.0.1:8787");
                    return ExitCode::from(2);
                }
            },
            ("--token", Some(value)) => token = Some(value),
            _ => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        }
    }
    let given = token.is_some();
    let token = match token.map_or_else(random_token, Ok) {
        Ok(token) => token,
        Err(e) => {
            eprintln!("could not make a token: {e}");
            return ExitCode::FAILURE;
        }
    };
    let server = match Server::start(listen, &token) {
        Ok(server) => server,
        Err(e) => {
            eprintln!("could not listen on {listen}: {e}");
            return ExitCode::FAILURE;
        }
    };
    println!("Celsus test server");
    println!("  address  {}", server.base_url());
    // A token the user chose is theirs to know; only one made here is shown.
    println!(
        "  key      {}",
        if given { "the one you gave" } else { &token }
    );
    println!("  models   {MODEL}, {MODEL_NO_CREDIT}, {MODEL_BUSY}");
    if !listen.ip().is_loopback() {
        println!();
        println!(
            "It is listening beyond this computer, over plain HTTP: anyone on the same network can read"
        );
        println!(
            "what is sent to it, the key included. Use it on a network you trust and stop it afterwards."
        );
    }
    println!();
    println!("Stop it with Ctrl+C.");
    loop {
        std::thread::park();
    }
}
