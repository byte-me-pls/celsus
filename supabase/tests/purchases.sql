-- Run after tests/allowance.sql, on the same database: `supabase/tests/run.sh` does it.
\set ON_ERROR_STOP on
\o /dev/null

insert into auth.users (id, email) values ('00000000-0000-0000-0000-00000000000c', 'c@example.com');

-- A reader cannot record a purchase, nor see anyone else's.
set role authenticated;
set request.jwt.claim.sub = '00000000-0000-0000-0000-00000000000c';
select pg_temp.expect_error($$select public.record_purchase('e1', auth.uid(), 'pack', 'pages_1000')$$, 'permission denied');
select pg_temp.expect_error($$insert into public.purchases (event_id, user_id, kind, product) values ('x', auth.uid(), 'pack', 'p')$$, 'permission denied');
reset role;

set role service_role;
do $$
declare c uuid := '00000000-0000-0000-0000-00000000000c';
begin
  -- A pack adds 1,000 pages to what was bought, once however often it is told.
  assert public.record_purchase('pack-1', c, 'pack', 'celsus_pages_1000');
  assert not public.record_purchase('pack-1', c, 'pack', 'celsus_pages_1000'), 'the same event twice';
  assert (select bought_left from public.allowances where user_id = c) = 1800000;

  -- A month of the plan gives its pages until it ends; they are taken after the free ones.
  assert public.record_purchase('plan-1', c, 'plan', 'celsus_monthly_1000', now() + interval '30 days');
  assert (select (plan_left, bought_left) = (1800000, 1800000) from public.allowances where user_id = c);
  perform public.reserve_characters(c, 40000);
  assert (select (free_left, plan_left, bought_left) = (0, 1796000, 1800000) from public.allowances where user_id = c),
    'free, then the plan';

  -- A request that fails gives the plan's characters back to the plan.
  perform public.settle_usage(public.reserve_characters(c, 1000), false);
  assert (select plan_left from public.allowances where user_id = c) = 1796000;

  -- Paid again: the plan is full again. Ended: its pages go, what was bought stays.
  assert public.record_purchase('plan-2', c, 'plan', 'celsus_monthly_1000', now() + interval '60 days');
  assert (select plan_left from public.allowances where user_id = c) = 1800000;
  assert public.record_purchase('plan-end-1', c, 'plan_end', 'celsus_monthly_1000');
  assert (select (plan_left, bought_left) = (0, 1800000) from public.allowances where user_id = c);

  -- A plan that ran out without being told of is not counted.
  update public.allowances set plan_left = 500000, plan_until = now() - interval '1 day' where user_id = c;
  perform public.reserve_characters(c, 1000);
  assert (select (plan_left, bought_left) = (500000, 1799000) from public.allowances where user_id = c);

  -- A pack paid back is taken away, as far as it is left.
  assert public.record_purchase('refund-1', c, 'refund', 'celsus_pages_1000');
  assert (select bought_left from public.allowances where user_id = c) = 0;
  assert (select characters from public.purchases where event_id = 'refund-1') = -1799000;
end $$;

-- What is not a purchase is refused, and changes nothing.
select pg_temp.expect_error($$select public.record_purchase('p', '00000000-0000-0000-0000-00000000000c', 'plan', 'm', now() - interval '1 day')$$, 'plan_has_ended');
select pg_temp.expect_error($$select public.record_purchase('q', '00000000-0000-0000-0000-00000000000c', 'gift', 'm')$$, 'bad_kind');
select pg_temp.expect_error($$select public.record_purchase('r', '00000000-0000-0000-0000-0000000000ff', 'pack', 'm')$$, 'no_such_reader');
select pg_temp.expect_error($$select public.record_purchase('', '00000000-0000-0000-0000-00000000000c', 'pack', 'm')$$, 'bad_event');
do $$ begin
  assert (select count(*) from public.purchases where event_id in ('p', 'q', 'r')) = 0;
end $$;
reset role;

-- The reader sees their plan and their purchases.
set role authenticated;
set request.jwt.claim.sub = '00000000-0000-0000-0000-00000000000c';
do $$ begin
  assert (select plan_left from public.my_allowance()) = 0, 'an ended plan shows nothing left';
  assert (select count(*) from public.purchases) = 5;
end $$;
reset role;

\echo 'purchases: all passed'

-- A reader deletes their own account, and everything of theirs goes with it; nobody else's.
\o /dev/null
set role anon;
select pg_temp.expect_error($$select public.delete_me()$$, 'permission denied');
reset role;
set role authenticated;
set request.jwt.claim.sub = '00000000-0000-0000-0000-00000000000c';
select public.delete_me();
reset role;
do $$ begin
  assert not exists (select 1 from auth.users where id = '00000000-0000-0000-0000-00000000000c');
  assert not exists (select 1 from public.allowances where user_id = '00000000-0000-0000-0000-00000000000c');
  assert not exists (select 1 from public.purchases where user_id = '00000000-0000-0000-0000-00000000000c');
  assert exists (select 1 from auth.users where id = '00000000-0000-0000-0000-00000000000a');
end $$;
\echo 'delete account: all passed'
