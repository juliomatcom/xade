//! Live database statistics for the Database window: file sizes, pragmas, tables and foreign keys.

use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use rusqlite::Connection;

use crate::schema::to_u64;
use crate::StoreError;

/// FTS5 keeps its index in tables named `<virtual table>_<suffix>`; they are not user-facing.
const FTS_SHADOW_SUFFIXES: [&str; 5] = ["data", "idx", "content", "docsize", "config"];

fn is_virtual_sql(sql: Option<&str>) -> bool {
    sql.is_some_and(|s| {
        s.trim_start()
            .to_ascii_uppercase()
            .starts_with("CREATE VIRTUAL TABLE")
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DbStats {
    pub path: PathBuf,
    pub db_bytes: u64,
    pub wal_bytes: u64,
    pub shm_bytes: u64,
    pub schema_version: u32,
    pub page_size: u64,
    pub page_count: u64,
    pub freelist_count: u64,
    pub journal_mode: String,
    pub sqlite_version: String,
    /// Page cache of the reading connection.
    pub cache_size_bytes: u64,
    pub busy_timeout_ms: u64,
    pub trigger_count: usize,
    /// Most rows first, then by name.
    pub tables: Vec<TableStats>,
    pub foreign_keys: Vec<ForeignKeyEdge>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableStats {
    pub name: String,
    pub is_virtual: bool,
    pub row_count: u64,
    pub columns: Vec<ColumnInfo>,
    pub index_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnInfo {
    pub name: String,
    pub col_type: String,
    pub pk: bool,
    pub notnull: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForeignKeyEdge {
    pub from_table: String,
    pub from_column: String,
    pub to_table: String,
    pub to_column: String,
}

/// Size of `path` with `suffix` appended to its file name; 0 when the file is missing.
fn file_len(path: &Path, suffix: &str) -> u64 {
    let mut full: OsString = path.as_os_str().to_owned();
    full.push(suffix);
    std::fs::metadata(PathBuf::from(full)).map_or(0, |m| m.len())
}

fn quote_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn pragma_u64(conn: &Connection, name: &str) -> Result<u64, StoreError> {
    let v: i64 = conn.query_row(&format!("PRAGMA {name}"), [], |r| r.get(0))?;
    Ok(to_u64(v))
}

pub(crate) fn db_stats(conn: &Connection, path: &Path) -> Result<DbStats, StoreError> {
    let schema_version = u32::try_from(pragma_u64(conn, "user_version")?).unwrap_or(u32::MAX);
    let journal_mode: String = conn.query_row("PRAGMA journal_mode", [], |r| r.get(0))?;
    let sqlite_version: String = conn.query_row("SELECT sqlite_version()", [], |r| r.get(0))?;
    let page_size = pragma_u64(conn, "page_size")?;
    // A negative cache size is in KiB, a positive one in pages.
    let cache_size: i64 = conn.query_row("PRAGMA cache_size", [], |r| r.get(0))?;
    let cache_size_bytes = if cache_size < 0 {
        cache_size.unsigned_abs().saturating_mul(1024)
    } else {
        to_u64(cache_size).saturating_mul(page_size)
    };
    let busy_timeout_ms = pragma_u64(conn, "busy_timeout")?;
    let trigger_count = to_u64(conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'trigger'",
        [],
        |r| r.get::<_, i64>(0),
    )?) as usize;

    let mut stmt = conn.prepare(
        "SELECT name, sql FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
    )?;
    let listed: Vec<(String, Option<String>)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;

    let shadows: HashSet<String> = listed
        .iter()
        .filter(|(_, sql)| is_virtual_sql(sql.as_deref()))
        .flat_map(|(vtab, _)| {
            FTS_SHADOW_SUFFIXES
                .iter()
                .map(move |suffix| format!("{vtab}_{suffix}"))
        })
        .collect();

    let mut tables = Vec::new();
    let mut foreign_keys = Vec::new();
    for (name, sql) in listed {
        if shadows.contains(&name) {
            continue;
        }
        let quoted = quote_ident(&name);
        let is_virtual = is_virtual_sql(sql.as_deref());

        let mut cols = conn.prepare(&format!("PRAGMA table_info({quoted})"))?;
        let columns = cols
            .query_map([], |r| {
                Ok(ColumnInfo {
                    name: r.get(1)?,
                    col_type: r.get(2)?,
                    notnull: r.get::<_, i64>(3)? != 0,
                    pk: r.get::<_, i64>(5)? > 0,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let mut idx = conn.prepare(&format!("PRAGMA index_list({quoted})"))?;
        let index_count = idx.query_map([], |_| Ok(()))?.count();

        let mut fks = conn.prepare(&format!("PRAGMA foreign_key_list({quoted})"))?;
        let edges = fks
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(4)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        for (to_table, from_column, to_column) in edges {
            foreign_keys.push(ForeignKeyEdge {
                from_table: name.clone(),
                from_column,
                to_table,
                to_column: to_column.unwrap_or_default(),
            });
        }

        let row_count = to_u64(conn.query_row(
            &format!("SELECT COUNT(*) FROM {quoted}"),
            [],
            |r| r.get::<_, i64>(0),
        )?);
        tables.push(TableStats {
            name,
            is_virtual,
            row_count,
            columns,
            index_count,
        });
    }
    tables.sort_by(|a, b| {
        b.row_count
            .cmp(&a.row_count)
            .then_with(|| a.name.cmp(&b.name))
    });

    Ok(DbStats {
        path: path.to_path_buf(),
        db_bytes: file_len(path, ""),
        wal_bytes: file_len(path, "-wal"),
        shm_bytes: file_len(path, "-shm"),
        schema_version,
        page_size,
        page_count: pragma_u64(conn, "page_count")?,
        freelist_count: pragma_u64(conn, "freelist_count")?,
        journal_mode,
        sqlite_version,
        cache_size_bytes,
        busy_timeout_ms,
        trigger_count,
        tables,
        foreign_keys,
    })
}
