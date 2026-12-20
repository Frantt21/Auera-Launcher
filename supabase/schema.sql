create table if not exists public.auera_sync (
    user_id uuid primary key references auth.users(id) on delete cascade,
    username text,
    nickname text,
    playing_game_id text,
    playing_game_title text,
    playing_since bigint,
    presence_updated_at bigint not null default 0,
    payload jsonb not null default '{"version":1,"games":[],"folders":[],"prefs":{}}'::jsonb,
    updated_at bigint not null default 0
);

alter table public.auera_sync add column if not exists username text;
alter table public.auera_sync add column if not exists nickname text;
alter table public.auera_sync add column if not exists playing_game_id text;
alter table public.auera_sync add column if not exists playing_game_title text;
alter table public.auera_sync add column if not exists playing_since bigint;
alter table public.auera_sync add column if not exists presence_updated_at bigint not null default 0;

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

-- Mantiene el latido con hora del servidor y normaliza un estado vacío.
create or replace function public.auera_presence_guard()
returns trigger
language plpgsql
set search_path = public
as $$
begin
    if TG_OP = 'INSERT' then
        NEW.presence_updated_at := (extract(epoch from clock_timestamp()) * 1000)::bigint;
    elsif NEW.presence_updated_at is distinct from OLD.presence_updated_at
        or NEW.playing_game_id is distinct from OLD.playing_game_id
        or NEW.playing_game_title is distinct from OLD.playing_game_title
        or NEW.playing_since is distinct from OLD.playing_since then
        NEW.presence_updated_at := (extract(epoch from clock_timestamp()) * 1000)::bigint;
    end if;

    if NEW.playing_game_id is null or btrim(NEW.playing_game_id) = '' then
        NEW.playing_game_id := null;
        NEW.playing_game_title := null;
        NEW.playing_since := null;
    end if;
    return NEW;
end;
$$;

drop trigger if exists auera_sync_presence_guard on public.auera_sync;
create trigger auera_sync_presence_guard
    before insert or update on public.auera_sync
    for each row
    execute function public.auera_presence_guard();

-- Emergencia: limpia juegos cuyo último pulso tiene más de 2 minutos.
-- Un trigger no puede ejecutarse por el paso del tiempo, así que pg_cron lo
-- invoca cada minuto; el guard anterior mantiene la marca en hora del servidor.
create or replace function public.auera_clear_stale_presence()
returns integer
language plpgsql
security definer
set search_path = public
as $$
declare
    cleared integer;
    now_ms bigint := (extract(epoch from clock_timestamp()) * 1000)::bigint;
begin
    update public.auera_sync
       set playing_game_id = null,
           playing_game_title = null,
           playing_since = null
     where (playing_game_id is not null
            or playing_game_title is not null
            or playing_since is not null)
       and presence_updated_at < now_ms - 120000;
    get diagnostics cleared = row_count;
    return cleared;
end;
$$;

revoke all on function public.auera_clear_stale_presence() from public;
revoke all on function public.auera_clear_stale_presence() from anon;
revoke all on function public.auera_clear_stale_presence() from authenticated;

do $do$
begin
    begin
        execute 'create extension if not exists pg_cron with schema pg_catalog';
        execute 'grant usage on schema cron to postgres';
        execute 'grant all privileges on all tables in schema cron to postgres';
    exception when others then
        raise notice 'No se pudo habilitar pg_cron: %', sqlerrm;
    end;

    if exists (select 1 from pg_extension where extname = 'pg_cron') then
        if exists (
            select 1
            from cron.job
            where jobname = 'auera-clear-stale-presence'
        ) then
            perform cron.unschedule('auera-clear-stale-presence');
        end if;
        perform cron.schedule(
            'auera-clear-stale-presence',
            '* * * * *',
            'select public.auera_clear_stale_presence();'
        );
    end if;
end
$do$;
