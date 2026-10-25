use std::path::Path;

use devledger_application::ports::{CheckoutStore, StoreResult};
use devledger_domain::common::Timestamp;
use devledger_domain::repositories::{LocalCheckout, LocalCheckoutId, Repository, RepositoryId};
use rusqlite::{Connection, OptionalExtension as _, Row, params};

use super::codec::{
    collect_rows, id_text, opt_id_text, path_bytes, read_id, read_opt_id, read_path, read_timestamp,
};
use super::{SqliteStore, require_change};

const COLUMNS: &str = "id, repository_id, path, display_name, last_discovered_at";

fn checkout_from_row(row: &Row<'_>) -> rusqlite::Result<LocalCheckout> {
    Ok(LocalCheckout {
        id: read_id(row, 0)?,
        repository_id: read_opt_id(row, 1)?,
        path: read_path(row, 2)?,
        display_name: row.get(3)?,
        last_discovered_at: read_timestamp(row, 4)?,
    })
}

fn insert(conn: &Connection, checkout: &LocalCheckout) -> rusqlite::Result<usize> {
    conn.execute(
        &format!("INSERT INTO local_checkouts ({COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5)"),
        params![
            id_text(checkout.id),
            opt_id_text(checkout.repository_id),
            path_bytes(&checkout.path),
            checkout.display_name,
            checkout.last_discovered_at.unix_millis(),
        ],
    )
}

impl CheckoutStore for SqliteStore {
    fn insert_checkout(&self, checkout: &LocalCheckout) -> StoreResult<()> {
        self.with_connection(|conn| insert(conn, checkout).map(|_| ()))
    }

    fn update_checkout(&self, checkout: &LocalCheckout) -> StoreResult<()> {
        let changed = self.with_connection(|conn| {
            conn.execute(
                "UPDATE local_checkouts SET repository_id = ?2, path = ?3, display_name = ?4, \
                 last_discovered_at = ?5 WHERE id = ?1",
                params![
                    id_text(checkout.id),
                    opt_id_text(checkout.repository_id),
                    path_bytes(&checkout.path),
                    checkout.display_name,
                    checkout.last_discovered_at.unix_millis(),
                ],
            )
        })?;
        require_change(changed, "checkout")
    }

    fn get_checkout(&self, id: LocalCheckoutId) -> StoreResult<Option<LocalCheckout>> {
        self.with_connection(|conn| {
            conn.query_row(
                &format!("SELECT {COLUMNS} FROM local_checkouts WHERE id = ?1"),
                [id_text(id)],
                checkout_from_row,
            )
            .optional()
        })
    }

    fn find_checkout_by_path(&self, path: &Path) -> StoreResult<Option<LocalCheckout>> {
        self.with_connection(|conn| {
            conn.query_row(
                &format!("SELECT {COLUMNS} FROM local_checkouts WHERE path = ?1"),
                [path_bytes(path)],
                checkout_from_row,
            )
            .optional()
        })
    }

    fn list_checkouts(&self) -> StoreResult<Vec<LocalCheckout>> {
        self.with_connection(|conn| {
            let mut statement = conn.prepare_cached(&format!(
                "SELECT {COLUMNS} FROM local_checkouts ORDER BY path"
            ))?;
            collect_rows(&mut statement, [], checkout_from_row)
        })
    }

    fn list_checkouts_for_repository(&self, id: RepositoryId) -> StoreResult<Vec<LocalCheckout>> {
        self.with_connection(|conn| {
            let mut statement = conn.prepare_cached(&format!(
                "SELECT {COLUMNS} FROM local_checkouts WHERE repository_id = ?1 ORDER BY path"
            ))?;
            collect_rows(&mut statement, [id_text(id)], checkout_from_row)
        })
    }

    fn delete_checkout(&self, id: LocalCheckoutId) -> StoreResult<()> {
        let changed = self.with_connection(|conn| {
            conn.execute("DELETE FROM local_checkouts WHERE id = ?1", [id_text(id)])
        })?;
        require_change(changed, "checkout")
    }

    fn touch_checkouts(&self, ids: &[LocalCheckoutId], at: Timestamp) -> StoreResult<()> {
        if ids.is_empty() {
            return Ok(());
        }
        self.with_connection(|conn| {
            let tx = conn.transaction()?;
            {
                let mut update =
                    tx.prepare("UPDATE local_checkouts SET last_discovered_at = ?1 WHERE id = ?2")?;
                for id in ids {
                    update.execute(params![at.unix_millis(), id_text(*id)])?;
                }
            }
            tx.commit()
        })
    }

    fn register_checkout(
        &self,
        new_repository: Option<&Repository>,
        checkout: &LocalCheckout,
    ) -> StoreResult<()> {
        self.with_connection(|conn| {
            // Dropping the transaction on error rolls both inserts back.
            let tx = conn.transaction()?;
            if let Some(repository) = new_repository {
                super::repositories::insert(&tx, repository)?;
            }
            insert(&tx, checkout)?;
            tx.commit()
        })
    }
}
