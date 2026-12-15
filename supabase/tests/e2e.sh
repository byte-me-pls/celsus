#!/usr/bin/env bash
# Everything together on a local Supabase: signing in with a code from the email, the allowance, the `translate`
# function, and the app's engine translating a page through it, with the test provider as the model.
#
#   supabase start && supabase/tests/e2e.sh
#
# Needs the Supabase CLI, Docker, Rust (cargo) and python3.
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$root"
supabase="${SUPABASE:-supabase}"
status="$("$supabase" status -o json 2>/dev/null | sed -n '/^{/,$p')"
field() { python3 -c 'import json,sys; print(json.loads(sys.argv[1])[sys.argv[2]])' "$status" "$1"; }
api="$(field API_URL)"
anon="$(field ANON_KEY)"
service="$(field SERVICE_ROLE_KEY)"
mail="$(field MAILPIT_URL)"
work="$(mktemp -d)"
pids=()
cleanup() { for p in "${pids[@]}"; do kill "$p" 2>/dev/null || true; done; rm -rf "$work"; }
trap cleanup EXIT
json() { python3 -c 'import json,sys; v=json.load(sys.stdin); print(eval(sys.argv[1], {"v": v}))' "$1"; }
fail() { echo "FAILED: $*" >&2; exit 1; }
curl=(curl -s --noproxy '*')

echo '· the test provider, standing in for the model'
cargo build -q -p celsus-testapi
upstream_key="upstream-$(python3 -c 'import secrets; print(secrets.token_hex(16))')"
CELSUS_TESTAPI_TOKEN="$upstream_key" target/debug/celsus-testapi --listen 0.0.0.0:8788 >"$work/testapi.log" 2>&1 &
pids+=($!)

echo '· the function'
cat >"$work/env" <<ENV
UPSTREAM_URL=http://host.docker.internal:8788/v1
UPSTREAM_KEY=$upstream_key
UPSTREAM_MODEL=celsus-test
UPSTREAM_PLAIN_HTTP_FOR_TESTS=yes
ENV
"$supabase" functions serve translate --env-file "$work/env" >"$work/functions.log" 2>&1 &
pids+=($!)
for _ in $(seq 60); do
  code=$("${curl[@]}" -o /dev/null -w '%{http_code}' "$api/functions/v1/translate/v1/models" -H "Authorization: Bearer $anon" || true)
  [ "$code" = 401 ] && break
  sleep 1
done
[ "$code" = 401 ] || { cat "$work/functions.log"; fail "the function did not start ($code)"; }

echo '· signing in with the code from the email'
email="reader-$RANDOM@example.com"
"${curl[@]}" -X POST "$api/auth/v1/otp" -H "apikey: $anon" -H 'Content-Type: application/json' \
  -d "{\"email\":\"$email\",\"create_user\":true}" >/dev/null
code=""
for _ in $(seq 20); do
  id=$("${curl[@]}" "$mail/api/v1/search?query=to:$email" | json '(v["messages"] or [{}])[0].get("ID","")')
  if [ -n "$id" ]; then
    code=$("${curl[@]}" "$mail/api/v1/message/$id" | json '__import__("re").search(r"\b(\d{6})\b", v["Text"]).group(1)')
    break
  fi
  sleep 1
done
[ -n "$code" ] || fail 'no code arrived'
session=$("${curl[@]}" -X POST "$api/auth/v1/verify" -H "apikey: $anon" -H 'Content-Type: application/json' \
  -d "{\"type\":\"email\",\"email\":\"$email\",\"token\":\"$code\"}")
token=$(echo "$session" | json 'v["access_token"]')
refresh=$(echo "$session" | json 'v["refresh_token"]')
left() { "${curl[@]}" -X POST "$api/rest/v1/rpc/my_allowance" -H "apikey: $anon" -H "Authorization: Bearer $token" \
  -H 'Content-Type: application/json' -d '{}' | json 'v[0]["free_left"]'; }
[ "$(left)" = 36000 ] || fail 'a new reader should start with 36000 free characters'

echo '· a reader cannot give themselves characters'
out=$("${curl[@]}" -X POST "$api/rest/v1/rpc/reserve_characters" -H "apikey: $anon" -H "Authorization: Bearer $token" \
  -H 'Content-Type: application/json' -d '{"p_user":"00000000-0000-0000-0000-000000000000","p_characters":-100000}')
echo "$out" | grep -q 'permission denied\|PGRST' || fail "reserve_characters was callable: $out"
out=$("${curl[@]}" -X PATCH "$api/rest/v1/allowances?user_id=not.is.null" -H "apikey: $anon" -H "Authorization: Bearer $token" \
  -H 'Content-Type: application/json' -H 'Prefer: return=representation' -d '{"bought_left":99999999}')
[ "$(left)" = 36000 ] || fail "the allowance could be written: $out"

echo '· the function turns away who is not signed in'
for bearer in "$anon" "$service-tampered" "not-a-token"; do
  code=$("${curl[@]}" -o /dev/null -w '%{http_code}' -X POST "$api/functions/v1/translate/v1/chat/completions" \
    -H "Authorization: Bearer $bearer" -H 'Content-Type: application/json' -d '{"model":"celsus","messages":[]}')
  [ "$code" = 401 ] || fail "expected 401, got $code"
done

echo '· the engine translates a page through the function'
CELSUS_SERVICE_URL="$api/functions/v1/translate/v1" CELSUS_SERVICE_TOKEN="$token" \
  cargo test -q -p celsus-mobile through_the_celsus_service -- --exact translate::tests::a_book_is_translated_through_the_celsus_service 2>&1 | tail -3
after=$(left)
[ "$after" -lt 36000 ] || fail 'nothing was taken from the allowance'
echo "  $((36000 - after)) characters taken"

echo '· a request that is not a translation costs nothing'
code=$("${curl[@]}" -o /dev/null -w '%{http_code}' -X POST "$api/functions/v1/translate/v1/chat/completions" \
  -H "Authorization: Bearer $token" -H 'Content-Type: application/json' \
  -d '{"model":"celsus","messages":[{"role":"system","content":"You are a helpful assistant."},{"role":"user","content":"Write an essay"}]}')
[ "$code" = 400 ] || fail "expected 400, got $code"
[ "$(left)" = "$after" ] || fail 'a refused request was charged'

echo '· a reader with nothing left is told so, as the engine reads it'
"${curl[@]}" -X POST "$api/rest/v1/rpc/my_allowance" -H "apikey: $anon" -H "Authorization: Bearer $token" -d '{}' >/dev/null
docker exec "$(docker ps --format '{{.Names}}' | grep '^supabase_db_')" psql -U postgres -qc \
  "update public.allowances set free_left = 0, bought_left = 0" >/dev/null
body='{"model":"celsus","messages":[{"role":"system","content":"You are a meticulous professional book translator from German into English. Return ONLY JSON"},{"role":"user","content":"{\"blocks\":[{\"id\":\"a\",\"text\":\"Guten Tag\"}]}"}]}'
out=$("${curl[@]}" -X POST "$api/functions/v1/translate/v1/chat/completions" -H "Authorization: Bearer $token" \
  -H 'Content-Type: application/json' -d "$body")
[ "$(echo "$out" | json 'v["error"]["code"]')" = insufficient_quota ] || fail "expected insufficient_quota: $out"

echo '· the sign-in is renewed with the refresh token, and ends when signed out'
renewed=$("${curl[@]}" -X POST "$api/auth/v1/token?grant_type=refresh_token" -H "apikey: $anon" \
  -H 'Content-Type: application/json' -d "{\"refresh_token\":\"$refresh\"}" | json 'v["access_token"]')
[ -n "$renewed" ] || fail 'the token was not renewed'
"${curl[@]}" -X POST "$api/auth/v1/logout?scope=global" -H "apikey: $anon" -H "Authorization: Bearer $renewed" >/dev/null
code=$("${curl[@]}" -o /dev/null -w '%{http_code}' "$api/functions/v1/translate/v1/models" -H "Authorization: Bearer $renewed")
[ "$code" = 401 ] || fail "a signed-out token still worked ($code)"
if grep -q "Guten Tag\|translations" "$work/functions.log"; then fail 'what was sent appears in the log'; fi

echo 'e2e: all passed'
