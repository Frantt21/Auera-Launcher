create table if not exists public.auera_sync (
    user_id uuid primary key references auth.users(id) on delete cascade,
    username text,
    nickname text,
    payload jsonb not null default '{"version":1,"games":[],"folders":[],"prefs":{}}'::jsonb,
    updated_at bigint not null default 0
);

alter table public.auera_sync add column if not exists username text;
alter table public.auera_sync add column if not exists nickname text;

create unique index if not exists auera_sync_username_key
    on public.auera_sync (lower(username))
    where username is not null and username <> '';

alter table public.auera_sync enable row level security;

drop policy if exists "auera_sync_own_rows" on public.auera_sync;
create policy "auera_sync_own_rows"
    on public.auera_sync
    for all
    to authenticated
    using (auth.uid() = user_id)
    with check (auth.uid() = user_id);

revoke all on table public.auera_sync from anon;
grant select, insert, update on table public.auera_sync to authenticated;

create or replace function public.auera_username_available(candidate text)
returns boolean
language sql
stable
security definer
set search_path = public
as $$
    select not exists (
        select 1
        from public.auera_sync
        where lower(username) = lower(trim(candidate))
    );
$$;

revoke all on function public.auera_username_available(text) from public;
grant execute on function public.auera_username_available(text) to anon, authenticated;
