use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use sqlx::postgres::{PgConnectOptions, PgSslMode};
use sqlx::{ConnectOptions, PgConnection, PgPool, Row};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UnixStream};

// What a transaction has read of some tables so far: each one's index entries and its scans.
pub struct IndexReads {
    tables: BTreeMap<String, (i64, i64)>,
}

impl IndexReads {
    pub async fn new(connection: &mut PgConnection, schema: &str, tables: &[&str]) -> Self {
        let counted = sqlx::query(
            "select t.relname::text as relation,
                    (select coalesce(sum(pg_stat_get_xact_tuples_returned(x.indexrelid)), 0)::bigint
                     from pg_index x where x.indrelid = t.oid) as entries,
                    pg_stat_get_xact_numscans(t.oid) as scans
             from pg_class t
             join pg_namespace n on n.oid = t.relnamespace
             where n.nspname = $1 and t.relname = any($2)",
        )
        .bind(schema)
        .bind(tables)
        .fetch_all(connection)
        .await
        .unwrap();

        let read = |row| {
            (
                Row::get(row, "relation"),
                (Row::get(row, "entries"), Row::get(row, "scans")),
            )
        };
        Self {
            tables: counted.iter().map(read).collect(),
        }
    }

    // What a call read between two counts: each table's index entries, and its scans if any.
    pub fn since(&self, before: &Self) -> String {
        let mut read = Vec::new();
        for (table, (entries, scans)) in &self.tables {
            let (entries_before, scans_before) = before.tables[table];

            if entries > &entries_before {
                read.push(format!("{table} {}", entries - entries_before));
            }
            if scans > &scans_before {
                read.push(format!("{table} scanned {}", scans - scans_before));
            }
        }

        if read.is_empty() {
            return "nothing".to_string();
        }
        read.join(", ")
    }
}

// A relay to the test server that counts the server's ReadyForQuery messages: one per round trip.
pub struct RoundTrips {
    options: PgConnectOptions,
    count: Arc<AtomicUsize>,
}

impl RoundTrips {
    // Listens on a local port, relaying each connection unencrypted to the server `upstream` names.
    pub async fn new(upstream: &PgConnectOptions) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let count = Arc::new(AtomicUsize::new(0));

        let mut relayed_url = upstream.to_url_lossy();
        relayed_url.set_host(Some("127.0.0.1")).unwrap();
        relayed_url.set_port(Some(port)).unwrap();
        let options =
            PgConnectOptions::from_url(&relayed_url).unwrap().ssl_mode(PgSslMode::Disable);

        let upstream = upstream.clone();
        let counted = Arc::clone(&count);
        tokio::spawn(async move {
            loop {
                let (client, _) = listener.accept().await.unwrap();
                let (mut client_reads, mut client_writes) = client.into_split();

                let mut server_reads: Box<dyn AsyncRead + Unpin + Send>;
                let mut server_writes: Box<dyn AsyncWrite + Unpin + Send>;
                match upstream.get_socket() {
                    Some(directory) => {
                        let socket = directory.join(format!(".s.PGSQL.{}", upstream.get_port()));
                        let (reads, writes) =
                            UnixStream::connect(socket).await.unwrap().into_split();
                        server_reads = Box::new(reads);
                        server_writes = Box::new(writes);
                    }
                    None => {
                        let address = (upstream.get_host(), upstream.get_port());
                        let (reads, writes) =
                            TcpStream::connect(address).await.unwrap().into_split();
                        server_reads = Box::new(reads);
                        server_writes = Box::new(writes);
                    }
                }

                tokio::spawn(async move {
                    tokio::io::copy(&mut client_reads, &mut server_writes).await
                });

                let counted = Arc::clone(&counted);
                tokio::spawn(async move {
                    let mut header = [0; 5];
                    while server_reads.read_exact(&mut header).await.is_ok() {
                        let length =
                            u32::from_be_bytes([header[1], header[2], header[3], header[4]]);
                        let mut body = vec![0; length as usize - 4];
                        server_reads.read_exact(&mut body).await.unwrap();

                        if header[0] == b'Z' {
                            counted.fetch_add(1, Ordering::SeqCst);
                        }
                        client_writes.write_all(&header).await.unwrap();
                        client_writes.write_all(&body).await.unwrap();
                    }
                });
            }
        });

        Self { options, count }
    }

    // Where a store connects to be counted.
    pub fn options(&self) -> &PgConnectOptions {
        &self.options
    }

    // The round trips since the last take.
    pub fn take(&self) -> usize {
        self.count.swap(0, Ordering::SeqCst)
    }

    // The round trips since the last take, once the pool holds all its connections idle again.
    pub async fn take_once_released(&self, pool: &PgPool) -> usize {
        while pool.num_idle() < pool.size() as usize {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        self.take()
    }
}
