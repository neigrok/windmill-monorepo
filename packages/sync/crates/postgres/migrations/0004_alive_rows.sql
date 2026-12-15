-- A scope's alive rows by type and id, so a read of them all never meets a dead or a spent one.
create index rows_alive on sync.rows (scope_id, type, id) where state = 'present';
