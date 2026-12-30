use binding::receipts::{Receipt, ReceiptKind, ReceiptTable};
use product_gym::PRODUCT;
use sqlx::Row;
use sqlx::postgres::PgRow;
use sync_core::digest::PayloadDigest;
use sync_core::id::AccountId;
use sync_postgres::errors::{UnreadColumn, store_fault};
use sync_postgres::store::PgHandle;
use sync_server::errors::StoreFault;

// `gym.receipts`, keyed by the account, what the receipt is kept for and the id it was asked under.
#[derive(Default)]
pub struct PgReceipts;

impl PgReceipts {
    pub fn new() -> PgReceipts {
        PgReceipts
    }

    pub fn stored_receipt(kind: ReceiptKind, id: &str, row: &PgRow) -> Result<Receipt, StoreFault> {
        let digest: Option<String> = row.try_get("digest").map_err(store_fault)?;
        let result: Option<String> = row.try_get("result").map_err(store_fault)?;

        let digest =
            match digest {
                Some(hex) => Some(PayloadDigest::parse(&hex).map_err(|_| {
                    UnreadColumn::new(PRODUCT, "gym.receipts.digest", hex.as_bytes())
                })?),
                None => None,
            };
        Ok(Receipt::new(kind, id, digest, result.as_deref()))
    }
}

impl<H: PgHandle> ReceiptTable<H> for PgReceipts {
    async fn find(
        &self,
        handle: &mut H,
        account: &AccountId,
        kind: ReceiptKind,
        id: &str,
    ) -> Result<Option<Receipt>, StoreFault> {
        let found = sqlx::query(
            "select digest, result from gym.receipts where account = $1 and kind = $2 and id = $3",
        )
        .bind(account.as_str())
        .bind(kind.name())
        .bind(id)
        .fetch_optional(handle.connection())
        .await
        .map_err(store_fault)?;

        found.map(|row| Self::stored_receipt(kind, id, &row)).transpose()
    }

    async fn add(
        &self,
        handle: &mut H,
        account: &AccountId,
        receipts: &[Receipt],
    ) -> Result<(), StoreFault> {
        if receipts.is_empty() {
            return Ok(());
        }

        let kinds: Vec<&str> = receipts.iter().map(|receipt| receipt.kind().name()).collect();
        let ids: Vec<&str> = receipts.iter().map(Receipt::id).collect();
        let digests: Vec<Option<String>> =
            receipts.iter().map(|receipt| receipt.digest().map(ToString::to_string)).collect();
        let results: Vec<Option<&str>> = receipts.iter().map(Receipt::result).collect();

        sqlx::query(
            "insert into gym.receipts (account, kind, id, digest, result)
             select $1, kind, id, digest, result
             from unnest($2::text[], $3::text[], $4::text[], $5::text[])
               as row (kind, id, digest, result)
             on conflict (account, kind, id) do nothing",
        )
        .bind(account.as_str())
        .bind(kinds)
        .bind(ids)
        .bind(digests)
        .bind(results)
        .execute(handle.connection())
        .await
        .map_err(store_fault)?;

        Ok(())
    }

    async fn erase(&self, handle: &mut H, account: &AccountId) -> Result<(), StoreFault> {
        sqlx::query("delete from gym.receipts where account = $1")
            .bind(account.as_str())
            .execute(handle.connection())
            .await
            .map_err(store_fault)?;

        Ok(())
    }
}
