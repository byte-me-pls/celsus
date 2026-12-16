-- A reader can delete their own account, from the app: their allowance, usage and purchases go with it (they
-- refer to the user with `on delete cascade`). The stores keep their own record of what was paid.
create function public.delete_me() returns void
language plpgsql security definer set search_path = '' as $$
declare
  me uuid := auth.uid();
begin
  if me is null then
    raise exception 'not_signed_in';
  end if;
  delete from auth.users where id = me;
end $$;

revoke execute on function public.delete_me() from public, anon;
grant execute on function public.delete_me() to authenticated;
