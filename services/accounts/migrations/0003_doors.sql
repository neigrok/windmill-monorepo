-- A door and a ticket are saved over the version they were loaded at. Only added to, so the C++ server still runs on it.
alter table user_identities add column version bigint not null default 1;
alter table apple_tickets add column version bigint not null default 1;
create index apple_tickets_subject on apple_tickets (subject) where consumed_ms is null;
