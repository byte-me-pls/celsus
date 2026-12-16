-- What readers buy in the app stores, as RevenueCat tells of it.
--
-- Two things are sold: a pack of pages, which are added to what the reader bought and never run out, and a
-- monthly plan, which gives pages for as long as it is paid and keeps none of them past its end. Pages are kept
-- in characters, about 1,800 a page. Characters are taken free ones first, then the plan's, then those bought.
--
-- Only the `purchases` function, with the service role, records a purchase. Each store event is recorded once,
-- however often RevenueCat sends it.

alter table public.allowances
  -- Characters the plan gives until `plan_until`, and what is left of them.
  add column plan_left integer not null default 0 check (plan_left >= 0),
  add column plan_until timestamptz;

alter table public.usage add column from_plan integer not null default 0;

-- One row for each store event that changed an allowance.
create table public.purchases (
  event_id text primary key,
  user_id uuid not null references auth.users (id) on delete cascade,
  at timestamptz not null default now(),
  -- pack: characters added to those bought. plan: the plan started or was paid for again. plan_end: it
  -- ended. refund: a pack was paid back, and what is left of it taken away.
  kind text not null check (kind in ('pack', 'plan', 'plan_end', 'refund')),
  product text not null,
  characters bigint not null default 0
);

create index purchases_user_at on public.purchases (user_id, at desc);
alter table public.purchases enable row level security;
create policy "own purchases" on public.purchases for select to authenticated using (user_id = (select auth.uid()));
revoke insert, update, delete on public.purchases from anon, authenticated;

-- What each product gives: a pack and a month of the plan, each 1,000 pages.
create function public.pack_characters() returns bigint language sql immutable as $$ select 1800000::bigint $$;
create function public.plan_characters() returns integer language sql immutable as $$ select 1800000 $$;

-- Record a store event for `p_user`, once. `p_until` is when a plan paid for ends. Says whether it was new.
create function public.record_purchase(
  p_event text, p_user uuid, p_kind text, p_product text, p_until timestamptz default null
) returns boolean language plpgsql security definer set search_path = '' as $$
declare
  given bigint := 0;
  row public.allowances;
begin
  if p_event is null or length(p_event) = 0 or length(p_event) > 200 then
    raise exception 'bad_event';
  end if;
  if p_kind not in ('pack', 'plan', 'plan_end', 'refund') then
    raise exception 'bad_kind';
  end if;
  if p_kind = 'plan' and (p_until is null or p_until <= now()) then
    raise exception 'plan_has_ended';
  end if;
  if not exists (select 1 from auth.users where id = p_user) then
    raise exception 'no_such_reader';
  end if;
  -- Taken before anything changes, so that the same event sent twice at once is counted once.
  insert into public.purchases (event_id, user_id, kind, product)
    values (p_event, p_user, p_kind, p_product)
    on conflict (event_id) do nothing;
  if not found then
    return false;
  end if;
  row := private.allowance_row(p_user);
  if p_kind = 'pack' then
    given := public.pack_characters();
    update public.allowances set bought_left = bought_left + given, updated_at = now() where user_id = p_user;
  elsif p_kind = 'plan' then
    -- A month paid for: the plan's pages are full again, until the new end.
    given := public.plan_characters();
    update public.allowances
      set plan_left = public.plan_characters(), plan_until = greatest(p_until, coalesce(plan_until, p_until)),
          updated_at = now()
      where user_id = p_user;
  elsif p_kind = 'plan_end' then
    update public.allowances set plan_left = 0, plan_until = null, updated_at = now() where user_id = p_user;
  else
    -- What was paid back is taken away, as far as it is left.
    given := -least(row.bought_left, public.pack_characters());
    update public.allowances set bought_left = bought_left + given, updated_at = now() where user_id = p_user;
  end if;
  update public.purchases set characters = given where event_id = p_event;
  return true;
end $$;

-- The plan's characters count only while it is paid for.
create function private.plan_left(a public.allowances) returns integer
language sql stable set search_path = '' as $$
  select case when a.plan_until is not null and a.plan_until > now() then a.plan_left else 0 end
$$;

create or replace function public.reserve_characters(p_user uuid, p_characters integer)
returns uuid language plpgsql security definer set search_path = '' as $$
declare
  row public.allowances;
  plan integer;
  free_part integer;
  plan_part integer;
  bought_part integer;
  recent integer;
  new_id uuid;
begin
  if p_characters is null or p_characters <= 0 then
    raise exception 'nothing_to_count';
  end if;
  row := private.allowance_row(p_user);
  select count(*) into recent from public.usage where user_id = p_user and at > now() - interval '1 minute';
  if recent >= 60 then
    raise exception 'rate_limited';
  end if;
  plan := private.plan_left(row);
  if row.free_left + plan + row.bought_left < p_characters then
    raise exception 'out_of_credit';
  end if;
  free_part := least(row.free_left, p_characters);
  plan_part := least(plan, p_characters - free_part);
  bought_part := p_characters - free_part - plan_part;
  update public.allowances
    set free_left = free_left - free_part, plan_left = plan_left - plan_part,
        bought_left = bought_left - bought_part, updated_at = now()
    where user_id = p_user;
  insert into public.usage (user_id, characters, from_free, from_plan, from_bought)
    values (p_user, p_characters, free_part, plan_part, bought_part)
    returning usage.id into new_id;
  return new_id;
end $$;

create or replace function public.settle_usage(
  p_id uuid, p_ok boolean, p_model text default null, p_prompt_tokens integer default null,
  p_completion_tokens integer default null
) returns void language plpgsql security definer set search_path = '' as $$
declare
  u public.usage;
begin
  update public.usage
    set state = case when p_ok then 'done' else 'returned' end,
        model = p_model, prompt_tokens = p_prompt_tokens, completion_tokens = p_completion_tokens
    where id = p_id and state = 'reserved'
    returning * into u;
  if not found or p_ok then
    return;
  end if;
  update public.allowances
    set free_left = free_left + case
          when free_month = date_trunc('month', u.at at time zone 'utc')::date then u.from_free else 0 end,
        plan_left = plan_left + case when plan_until is not null and plan_until > now() then u.from_plan else 0 end,
        bought_left = bought_left + u.from_bought,
        updated_at = now()
    where user_id = u.user_id;
end $$;

drop function public.my_allowance();
create function public.my_allowance()
returns table (
  free_left integer, bought_left bigint, free_each_month integer, resets_on date, plan_left integer,
  plan_until timestamptz
)
language plpgsql security definer set search_path = '' as $$
declare
  me uuid := auth.uid();
  row public.allowances;
begin
  if me is null then
    raise exception 'not_signed_in';
  end if;
  row := private.allowance_row(me);
  return query select row.free_left, row.bought_left, public.free_characters(),
    (row.free_month + interval '1 month')::date, private.plan_left(row),
    case when private.plan_left(row) > 0 or row.plan_until > now() then row.plan_until end;
end $$;

revoke execute on function private.plan_left(public.allowances) from public, anon, authenticated;
revoke execute on function public.record_purchase(text, uuid, text, text, timestamptz) from public, anon, authenticated;
revoke execute on function public.my_allowance() from public, anon;
grant execute on function public.record_purchase(text, uuid, text, text, timestamptz) to service_role;
grant execute on function public.my_allowance() to authenticated;
