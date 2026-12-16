-- A kept revision, an answer and a call's parts each have the sha256 of their text beside them, so a read
-- proves them as it proves a row's.
alter table sync.text_revisions
  add column text_hash bytea check (octet_length(text_hash) = 32),
  add column archive_hash bytea check (octet_length(archive_hash) = 32);
update sync.text_revisions
  set text_hash = sha256(text), archive_hash = sha256(convert_to(archive, 'UTF8'));
alter table sync.text_revisions
  alter column text_hash set not null,
  alter column archive_hash set not null;

alter table sync.results add column result_hash bytea check (octet_length(result_hash) = 32);
update sync.results set result_hash = sha256(convert_to(result, 'UTF8')) where result is not null;
alter table sync.results
  add constraint results_hashed check ((result is null) = (result_hash is null));

alter table sync.requests
  add column result_hash bytea check (octet_length(result_hash) = 32),
  add column parts_hash bytea check (octet_length(parts_hash) = 32);
update sync.requests
  set result_hash = sha256(convert_to(result, 'UTF8')), parts_hash = sha256(convert_to(parts, 'UTF8'));
alter table sync.requests
  alter column parts_hash set not null,
  add constraint requests_hashed check ((result is null) = (result_hash is null));

-- The rule each type's `visible` flags were derived by, as `{type: rule}`: none where nobody recorded one.
alter table sync.meta add column visibility text not null default '{}';
