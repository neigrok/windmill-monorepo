-- A revoke owed to Apple is saved over the version it was loaded at. Only added to, so the C++ server still runs on it.
alter table owed_apple_revokes add column version bigint not null default 1;
