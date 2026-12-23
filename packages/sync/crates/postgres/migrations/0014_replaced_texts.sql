-- A replaced text is kept with the time it was replaced and nothing else.
alter table sync.text_revisions
  drop column archive,
  drop column archive_hash;
