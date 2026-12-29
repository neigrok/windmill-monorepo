-- Every entity the service saves carries how often it was written. Only added to, so the C++ server still runs on it.
alter table users add column version bigint not null default 1;
alter table sessions add column version bigint not null default 1;
alter table magic_links add column version bigint not null default 1;

-- A mail's place among its address's, so of two written at once one is refused. Null on a mail the C++ server wrote.
alter table magic_links add column ordinal bigint;
create unique index magic_links_email_ordinal on magic_links (email, ordinal);
