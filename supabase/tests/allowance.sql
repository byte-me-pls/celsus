-- Run on a database with tests/stub.sql and the migrations applied: `supabase/tests/run.sh` does it.
\set ON_ERROR_STOP on
\o /dev/null
create extension if not exists pgcrypto;

create function pg_temp.expect_error(statement text, wanted text) returns void language plpgsql as $$
begin
  execute statement;
  raise exception 'expected % from: %', wanted, statement;
exception when others then
  if position(wanted in sqlerrm) = 0 then
    raise exception 'expected %, got % from: %', wanted, sqlerrm, statement;
  end if;
end $$;

insert into auth.users (id, email) values
  ('00000000-0000-0000-0000-00000000000a', 'a@example.com'),
  ('00000000-0000-0000-0000-00000000000b', 'b@example.com');

-- A reader can see their own allowance, which starts at the month's free characters.
set role authenticated;
set request.jwt.claim.sub = '00000000-0000-0000-0000-00000000000a';
do $$ begin
  assert (select free_left from public.my_allowance()) = 36000, 'starts with the free characters';
  assert (select bought_left from public.my_allowance()) = 0;
end $$;

-- A reader can neither take nor give back characters, nor write their allowance.
select pg_temp.expect_error($$select public.reserve_characters('00000000-0000-0000-0000-00000000000a', 10)$$, 'permission denied');
select pg_temp.expect_error($$select public.settle_usage(gen_random_uuid(), false)$$, 'permission denied');
select pg_temp.expect_error($$update public.allowances set bought_left = 1000000$$, 'permission denied');
select pg_temp.expect_error($$insert into public.usage (user_id, characters, from_free, from_bought) values (auth.uid(), 1, 1, 0)$$, 'permission denied');
select pg_temp.expect_error($$select * from private.allowance_row(auth.uid())$$, 'permission denied');
reset role;

-- Nor can anyone who is not signed in.
set role anon;
select pg_temp.expect_error($$select * from public.my_allowance()$$, 'permission denied');
reset role;

-- The service role takes characters, free ones first, and gives them back when a request fails.
set role service_role;
do $$
declare
  a uuid := '00000000-0000-0000-0000-00000000000a';
  first uuid;
  second uuid;
begin
  update public.allowances set bought_left = 10000 where user_id = a;
  first := public.reserve_characters(a, 30000);
  second := public.reserve_characters(a, 8000);
  assert (select free_left from public.allowances where user_id = a) = 0;
  assert (select bought_left from public.allowances where user_id = a) = 8000, 'the rest from what was bought';
  perform public.settle_usage(second, false);
  assert (select (free_left, bought_left) = (6000, 10000) from public.allowances where user_id = a), 'given back where taken';
  -- Settling twice gives nothing back twice.
  perform public.settle_usage(second, false);
  perform public.settle_usage(first, true, 'some-model', 100, 50);
  assert (select (free_left, bought_left) = (6000, 10000) from public.allowances where user_id = a);
  assert (select state from public.usage where id = first) = 'done';
  assert (select prompt_tokens from public.usage where id = first) = 100;
end $$;

-- More than is left is refused, and nothing is taken.
select pg_temp.expect_error($$select public.reserve_characters('00000000-0000-0000-0000-00000000000a', 16001)$$, 'out_of_credit');
select pg_temp.expect_error($$select public.reserve_characters('00000000-0000-0000-0000-00000000000a', 0)$$, 'nothing_to_count');
do $$ begin
  assert (select (free_left, bought_left) = (6000, 10000) from public.allowances where user_id = '00000000-0000-0000-0000-00000000000a');
end $$;

-- A new month puts the free characters back; what was bought stays.
do $$
declare a uuid := '00000000-0000-0000-0000-00000000000a';
begin
  update public.allowances set free_month = free_month - interval '1 month', free_left = 0 where user_id = a;
  perform public.reserve_characters(a, 1000);
  assert (select (free_left, bought_left) = (35000, 10000) from public.allowances where user_id = a), 'free characters come back';
end $$;

-- Free characters of a month that has ended are not given back.
do $$
declare
  a uuid := '00000000-0000-0000-0000-00000000000a';
  old uuid;
begin
  old := public.reserve_characters(a, 500);
  update public.usage set at = at - interval '40 days' where id = old;
  perform public.settle_usage(old, false);
  assert (select free_left from public.allowances where user_id = a) = 34500;
end $$;

-- Sixty requests a minute at most.
do $$
declare b uuid := '00000000-0000-0000-0000-00000000000b';
begin
  for i in 1..60 loop
    perform public.reserve_characters(b, 1);
  end loop;
end $$;
select pg_temp.expect_error($$select public.reserve_characters('00000000-0000-0000-0000-00000000000b', 1)$$, 'rate_limited');
reset role;

-- Each reader sees only their own rows.
set role authenticated;
set request.jwt.claim.sub = '00000000-0000-0000-0000-00000000000b';
do $$ begin
  assert (select count(*) from public.allowances) = 1, 'only one row';
  assert (select count(*) from public.usage where user_id <> auth.uid()) = 0, 'no one else''s usage';
  assert (select count(*) from public.usage) = 60;
end $$;
reset role;

\echo 'allowance: all passed'
