//! Conversions between domain values and SQLite column values.

use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::str::FromStr;

use devledger_domain::common::{Id, Timestamp};
use rusqlite::types::Type;
use rusqlite::{Row, Statement};

pub(crate) fn id_text<T>(id: Id<T>) -> String {
    id.to_string()
}

pub(crate) fn opt_id_text<T>(id: Option<Id<T>>) -> Option<String> {
    id.map(id_text)
}

pub(crate) fn conversion_failure<E>(index: usize, kind: Type, error: E) -> rusqlite::Error
where
    E: std::error::Error + Send + Sync + 'static,
{
    rusqlite::Error::FromSqlConversionFailure(index, kind, Box::new(error))
}

pub(crate) fn read_id<T>(row: &Row<'_>, index: usize) -> rusqlite::Result<Id<T>> {
    let text: String = row.get(index)?;
    text.parse()
        .map_err(|e| conversion_failure(index, Type::Text, e))
}

pub(crate) fn read_opt_id<T>(row: &Row<'_>, index: usize) -> rusqlite::Result<Option<Id<T>>> {
    let text: Option<String> = row.get(index)?;
    text.map(|t| {
        t.parse()
            .map_err(|e| conversion_failure(index, Type::Text, e))
    })
    .transpose()
}

pub(crate) fn read_timestamp(row: &Row<'_>, index: usize) -> rusqlite::Result<Timestamp> {
    Ok(Timestamp::from_unix_millis(row.get(index)?))
}

pub(crate) fn read_opt_timestamp(
    row: &Row<'_>,
    index: usize,
) -> rusqlite::Result<Option<Timestamp>> {
    Ok(row
        .get::<_, Option<i64>>(index)?
        .map(Timestamp::from_unix_millis))
}

pub(crate) fn read_opt_parsed<T>(row: &Row<'_>, index: usize) -> rusqlite::Result<Option<T>>
where
    T: FromStr,
    T::Err: std::error::Error + Send + Sync + 'static,
{
    let text: Option<String> = row.get(index)?;
    text.map(|t| {
        t.parse()
            .map_err(|e| conversion_failure(index, Type::Text, e))
    })
    .transpose()
}

/// Paths are stored as raw bytes so non-UTF-8 names survive a round trip.
pub(crate) fn path_bytes(path: &Path) -> &[u8] {
    path.as_os_str().as_bytes()
}

pub(crate) fn read_path(row: &Row<'_>, index: usize) -> rusqlite::Result<PathBuf> {
    let bytes: Vec<u8> = row.get(index)?;
    Ok(PathBuf::from(OsString::from_vec(bytes)))
}

/// Runs a prepared query and collects every mapped row.
pub(crate) fn collect_rows<T, P>(
    statement: &mut Statement<'_>,
    params: P,
    map: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
) -> rusqlite::Result<Vec<T>>
where
    P: rusqlite::Params,
{
    statement.query_map(params, map)?.collect()
}
