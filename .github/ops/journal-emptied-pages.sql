-- What pages emptied before 23 December 2026 left behind: their older versions, their passages, and the echoes from them or
-- into them. Since then the save that leaves a page with no writing deletes these itself (PgJournal.cpp, pruneRevisions and
-- PgPageEchoes::erase), so this is needed once. ops-journal-emptied-pages.yml runs it and seals what it prints.
--
-- `mode` is count, which reads as a role that can only read, or erase. It prints counts alone, and an error its SQLSTATE
-- alone: a message can quote a value, and the workflow's log is public.

\set QUIET on
\set ON_ERROR_STOP on
\set VERBOSITY sqlstate
\pset tuples_only on
\pset format unaligned
\pset pager off

set statement_timeout = '30s';
set lock_timeout = '5s';

-- The characters a page may hold and still have no writing: Page::whitespace (Page.h).
\set blank 'E''\\t\\n\\u000b\\f\\r \\u00a0\\u1680\\u2000\\u2001\\u2002\\u2003\\u2004\\u2005\\u2006\\u2007\\u2008\\u2009\\u200a\\u2028\\u2029\\u202f\\u205f\\u3000\\ufeff'''

select :'mode' = 'erase' as erases \gset
\if :erases
begin;

-- Each page is held until the end, so nobody writes on it while what it left goes, and taken by day, as a save takes its pages.
with emptied as materialized (
  select user_id, day from journal_page where btrim(body, :blank) = '' order by user_id, day for update
),
versions as (
  delete from journal_page_revision version using emptied
  where version.user_id = emptied.user_id and version.day = emptied.day
  returning 1
),
echoes as (
  delete from journal_echo echo
  where exists (select from emptied where emptied.user_id = echo.user_id and emptied.day in (echo.trigger_day, echo.match_day))
  returning 1
),
passages as (
  delete from journal_span passage using emptied
  where passage.user_id = emptied.user_id and passage.day = emptied.day
  returning 1
)
select format('erased: %s older versions, %s echoes, %s passages',
  (select count(*) from versions), (select count(*) from echoes), (select count(*) from passages));
\else
set role pg_read_all_data;
begin read only;
\endif

with emptied as materialized (
  select user_id, day from journal_page where btrim(body, :blank) = ''
)
select format('left: %s older versions, %s echoes, %s passages, of %s emptied pages',
  (select count(*) from journal_page_revision join emptied using (user_id, day)),
  (select count(*) from journal_echo echo
    where exists (select from emptied where emptied.user_id = echo.user_id and emptied.day in (echo.trigger_day, echo.match_day))),
  (select count(*) from journal_span join emptied using (user_id, day)),
  (select count(*) from emptied));

commit;
