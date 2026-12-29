-- A key, a connection and its tokens are saved over the version they were loaded at. Only added to, so the C++ server
-- still runs on it.
alter table mcp_keys add column version bigint not null default 1;
alter table oauth_grants add column version bigint not null default 1;
alter table oauth_tokens add column version bigint not null default 1;
