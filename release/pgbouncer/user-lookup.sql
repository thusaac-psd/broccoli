-- The password lookup a PgBouncer in front of Broccoli's database runs as
-- its auth_user (the app role) for every login it has no auth_file entry for:
--   auth_query = SELECT uname, phash FROM pgbouncer.user_lookup($1)
-- The server provisions a database role per plugin that uses SQL, with a
-- password it generates, so no auth_file can list them: PgBouncer has to
-- look each one up. pg_authid is readable only by a superuser, so a
-- superuser runs this file once, in Broccoli's database, with psql:
--   psql -v ON_ERROR_STOP=1 -v app=broccoli -U postgres -d broccoli -f user-lookup.sql
-- The function answers only for Broccoli's own logins: the app role that
-- calls it (session_user, since PgBouncer runs auth_query as its auth_user)
-- and the members of the plugin group role the server records in
-- public.plugin_group_role. Any other role in the cluster, a superuser above
-- all, gets no row, and only the app role may call it. It runs with the
-- definer's rights, so nothing the caller makes may stand in for what it
-- reads: every catalog it names is qualified, and pg_temp comes last on its
-- search_path, since Postgres otherwise searches the caller's temporary
-- relations first.
CREATE SCHEMA IF NOT EXISTS pgbouncer;
REVOKE ALL ON SCHEMA pgbouncer FROM PUBLIC;
CREATE OR REPLACE FUNCTION pgbouncer.user_lookup(username text, OUT uname text, OUT phash text)
  RETURNS record
  LANGUAGE plpgsql STABLE SECURITY DEFINER
  SET search_path = pg_catalog, pg_temp
AS $$
DECLARE
  candidate oid;
  ours boolean;
BEGIN
  SELECT a.oid, a.rolname::text, a.rolpassword::text INTO candidate, uname, phash
    FROM pg_catalog.pg_authid a
   WHERE a.rolname = username
     AND a.rolcanlogin
     AND NOT a.rolsuper
     AND (a.rolvaliduntil IS NULL OR a.rolvaliduntil > now());
  ours := uname IS NOT NULL AND uname = session_user;
  -- The plugin group's table exists once the server first migrated the
  -- database, so the file applies before that.
  IF uname IS NOT NULL AND NOT ours AND to_regclass('public.plugin_group_role') IS NOT NULL THEN
    EXECUTE 'SELECT EXISTS (SELECT 1 FROM pg_catalog.pg_auth_members m
               JOIN public.plugin_group_role g ON m.roleid = g.name::regrole
              WHERE m.member = $1)'
      INTO ours USING candidate;
  END IF;
  IF NOT ours THEN
    uname := NULL;
    phash := NULL;
  END IF;
END
$$;
REVOKE ALL ON FUNCTION pgbouncer.user_lookup(text) FROM PUBLIC;
GRANT USAGE ON SCHEMA pgbouncer TO :"app";
GRANT EXECUTE ON FUNCTION pgbouncer.user_lookup(text) TO :"app";
