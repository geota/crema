//! `de1-history`: the shot history's database rules (#310,
//! `.scratch/history-sqlite/SPEC.md`).
//!
//! This is the pure half. It turns a stored row into the columns the schema
//! holds ([`derive`]), folds text for search ([`fold`]), types the queries
//! ([`query`]) and their cursors ([`cursor`]), works out what a write changed
//! ([`change`]), holds the schema text ([`schema`]) and builds the SQL for
//! every query ([`sql`]), combines per-family stat sums ([`stats`]), and
//! answers a search over rows in memory ([`search`], the shells' fallback
//! while the index can't answer).
//! [`reference`], behind the `dev-oracle` feature, is the same rules over
//! rows in memory: the spec the SQL is tested against.
//!
//! [`store`], behind the `store` feature, is the other half: the database
//! itself, over `rusqlite` with SQLite compiled in. The pure half opens no
//! database and touches no file. Shells never write SQL (SPEC rule 5).

pub mod capture;
pub mod change;
pub mod cursor;
pub mod derive;
pub mod fold;
pub mod query;
#[cfg(feature = "dev-oracle")]
pub mod reference;
pub mod schema;
pub mod search;
pub mod sql;
pub mod stats;
#[cfg(feature = "store")]
pub mod store;

pub use change::{ChangeKinds, ChangeSet};
pub use cursor::{Cursor, CursorError};
pub use derive::{DERIVE_V, Derived, derive_row, derive_value};
pub use fold::{MIN_SEARCH_CHARS, fold, search_needle};
pub use query::{
    Anchor, BeanScope, Chip, Dir, HistoryQuery, Live, LiveBean, LiveMethod, Sort, SortKey,
    SortValue,
};
pub use search::{HistorySearchMatches, history_search, history_search_json};
pub use stats::{FamilySums, combine, family_sums};
