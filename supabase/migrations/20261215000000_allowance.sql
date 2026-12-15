-- What each reader may still have translated by Celsus's own provider, and what they had translated.
--
-- Translations are counted in characters of the text sent to be translated; the app shows them as pages, about
-- 1,800 characters each. Every reader has a free allowance that comes back at the start of each month, and the
-- characters they bought, which do not run out. The free ones are used first.
--
-- Nothing here can be changed by a reader: the app may only read its own allowance. Characters are taken and
-- given back by the `translate` function, which runs with the service role.

create table public.allowances (
  user_id uuid primary key references auth.users (id) on delete cascade,
  -- Free characters left this month, and the month they belong to.
  free_left integer not null check (free_left >= 0),
  free_month date not null,
  -- Characters bought and not yet used.
  bought_left bigint not null default 0 check (bought_left >= 0),
  updated_at timestamptz not null default now()
);

-- One row for each request the function made on a reader's behalf.
create table public.usage (
  id uuid primary key default gen_random_uuid(),
  user_id uuid not null references auth.users (id) on delete cascade,
  at timestamptz not null default now(),
  -- What was taken from each part of the allowance, so that a failed request gives back exactly that.
  characters integer not null check (characters > 0),
  from_free integer not null,
  from_bought integer not null,
  -- reserved: the request is under way. done: it was answered. returned: it failed and was given back.
  state text not null default 'reserved' check (state in ('reserved', 'done', 'returned')),
  model text,
  prompt_tokens integer,
  completion_tokens integer
);

create index usage_user_at on public.usage (user_id, at desc);

alter table public.allowances enable row level security;
alter table public.usage enable row level security;

-- A reader sees their own rows and nothing else; nobody but the service role writes.
create policy "own allowance" on public.allowances for select to authenticated using (user_id = (select auth.uid()));
create policy "own usage" on public.usage for select to authenticated using (user_id = (select auth.uid()));
revoke insert, update, delete on public.allowances, public.usage from anon, authenticated;

-- The free characters each month: 20 pages.
create function public.free_characters() returns integer language sql immutable as $$ select 36000 $$;

-- Kept out of the schema the API serves.
create schema if not exists private;
revoke all on schema private from public, anon, authenticated;

-- The reader's row, created on first use and with this month's free characters put back if a new month began.
-- Locked until the transaction ends.
create function private.allowance_row(p_user uuid) returns public.allowances
language plpgsql security definer set search_path = '' as $$
declare
  this_month date := date_trunc('month', now() at time zone 'utc')::date;
  row public.allowances;
begin
  insert into public.allowances (user_id, free_left, free_month)
  values (p_user, public.free_characters(), this_month)
  on conflict (user_id) do nothing;
  select * into row from public.allowances where user_id = p_user for update;
  if row.free_month < this_month then
    update public.allowances
      set free_left = public.free_characters(), free_month = this_month, updated_at = now()
      where user_id = p_user
      returning * into row;
  end if;
  return row;
end $$;

-- Take `p_characters` from a reader's allowance for one request, and give the request's id. Raises
-- `out_of_credit` when there is not enough left, and `rate_limited` when the reader sent too many requests in
-- the last minute.
create function public.reserve_characters(p_user uuid, p_characters integer)
returns uuid language plpgsql security definer set search_path = '' as $$
declare
  row public.allowances;
  free_part integer;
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
  if row.free_left + row.bought_left < p_characters then
    raise exception 'out_of_credit';
  end if;
  free_part := least(row.free_left, p_characters);
  bought_part := p_characters - free_part;
  update public.allowances
    set free_left = free_left - free_part, bought_left = bought_left - bought_part, updated_at = now()
    where user_id = p_user;
  insert into public.usage (user_id, characters, from_free, from_bought)
    values (p_user, p_characters, free_part, bought_part)
    returning usage.id into new_id;
  return new_id;
end $$;

-- Say how a request ended. One that failed gives its characters back, to the parts they were taken from; free
-- characters of a month that has ended are not given back. A request is settled once.
create function public.settle_usage(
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
        bought_left = bought_left + u.from_bought,
        updated_at = now()
    where user_id = u.user_id;
end $$;

-- What the reader who asks has left, for the app to show.
create function public.my_allowance()
returns table (free_left integer, bought_left bigint, free_each_month integer, resets_on date)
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
    (row.free_month + interval '1 month')::date;
end $$;

-- Who may call what. Functions are executable by everyone unless taken away.
revoke execute on function private.allowance_row(uuid) from public, anon, authenticated;
revoke execute on function public.reserve_characters(uuid, integer) from public, anon, authenticated;
revoke execute on function public.settle_usage(uuid, boolean, text, integer, integer) from public, anon, authenticated;
revoke execute on function public.my_allowance() from public, anon;
grant execute on function public.reserve_characters(uuid, integer) to service_role;
grant execute on function public.settle_usage(uuid, boolean, text, integer, integer) to service_role;
grant execute on function public.my_allowance() to authenticated;
