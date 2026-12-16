#!/usr/bin/env bash
# Test the migrations on a throwaway Postgres: `supabase/tests/run.sh`. Needs Postgres 15 or later installed
# (initdb, pg_ctl and psql on PATH, or POSTGRES_BIN set to their folder).
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
bin="${POSTGRES_BIN:-$(dirname "$(command -v initdb || echo /usr/lib/postgresql/16/bin/initdb)")}"
data="$(mktemp -d)"
port="${PGPORT_TEST:-54329}"
trap '"$bin/pg_ctl" -D "$data" stop -m immediate >/dev/null 2>&1 || true; rm -rf "$data"' EXIT
"$bin/initdb" -D "$data" -U postgres -A trust >/dev/null
"$bin/pg_ctl" -D "$data" -o "-p $port -k $data -c listen_addresses=''" -l "$data/log" start >/dev/null
psql=(psql -h "$data" -p "$port" -U postgres -d postgres -q -v ON_ERROR_STOP=1)
"${psql[@]}" -f "$here/stub.sql"
for migration in "$here"/../migrations/*.sql; do
  "${psql[@]}" -f "$migration"
done
# One session for both, which share the helpers the first makes.
cat "$here/allowance.sql" "$here/purchases.sql" | "${psql[@]}"
