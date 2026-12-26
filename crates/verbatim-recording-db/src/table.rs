//! A table declared once: the macro [`table!`] takes a row's columns with their Rust
//! types, from which the table's CREATE, INSERT and SELECT, and each row's binding and
//! reading, come. A column renamed, added or given another type fails to compile
//! wherever a row is made or taken apart.

use std::fmt::Write as _;
use std::num::{NonZeroU32, NonZeroU64};

use rusqlite::types::{FromSql, ToSql, ValueRef};
use rusqlite::{Connection, Row, params_from_iter};

use crate::read::LoadDbError;

/// A value a column holds.
pub(crate) trait Column: ToSql + FromSql {
    /// Its SQL type.
    const TYPE: &'static str;
    /// Whether it may be null.
    const NULL: &'static str = " NOT NULL";
    /// The table whose row it names, where it names one.
    const OF: &'static str = "";
}

impl<T: Column> Column for Option<T> {
    const TYPE: &'static str = T::TYPE;
    const NULL: &'static str = "";
    const OF: &'static str = T::OF;
}

/// Gives each SQL type its Rust types.
macro_rules! columns {
    ($($sql:literal: $($held:ty),+;)+) => {
        $($(impl Column for $held { const TYPE: &'static str = $sql; })+)+
    };
}
columns! {
    " INTEGER": bool, i64, u32, u64, NonZeroU32, NonZeroU64;
    " TEXT": String;
    " BLOB": Vec<u8>;
}

/// A table's row.
pub(crate) trait Table: Sized {
    /// The table's name.
    const NAME: &'static str;
    /// Each column's name, then the rest of its declaration.
    const COLUMNS: &'static [[&'static str; 4]];
    /// The columns of its key, by which its rows are kept; empty for a table kept by
    /// its rows' ids.
    const KEY: &'static str;

    /// Its values, by the columns' order.
    fn values(&self) -> Vec<&dyn ToSql>;

    /// The row `row` holds.
    fn read(row: &Row<'_>) -> rusqlite::Result<Self>;

    /// The statement that makes the table.
    fn create() -> String {
        let columns: Vec<String> = Self::COLUMNS.iter().map(|column| column.concat()).collect();
        let columns = columns.join(", ");
        let end = match Self::KEY {
            "" => ") STRICT".to_owned(),
            key => format!(", PRIMARY KEY ({key})) STRICT, WITHOUT ROWID"),
        };
        format!("CREATE TABLE {} ({columns}{end};\n", Self::NAME)
    }

    /// Writes `rows` in one statement, whose text is prepared once.
    fn insert(db: &Connection, rows: &[Self]) -> rusqlite::Result<()> {
        if rows.is_empty() {
            return Ok(());
        }
        let row = format!("({})", vec!["?"; Self::COLUMNS.len()].join(", "));
        let rows_of = vec![row; rows.len()].join(", ");
        let mut query =
            db.prepare_cached(&format!("INSERT INTO {} VALUES {rows_of}", Self::NAME))?;
        query.execute(params_from_iter(rows.iter().flat_map(Self::values)))?;
        Ok(())
    }

    /// Its rows, in `order`, an ORDER BY clause or nothing; one whose value is no value
    /// of its column's is refused by its first two columns.
    fn select(db: &Connection, order: &str) -> Result<Vec<Self>, LoadDbError> {
        let columns: Vec<_> = Self::COLUMNS.iter().map(|[name, ..]| *name).collect();
        let sql = format!("SELECT {} FROM {} {order}", columns.join(", "), Self::NAME);
        let mut query = db.prepare(&sql)?;
        let mut rows = query.query([])?;
        let mut read = Vec::new();
        while let Some(row) = rows.next()? {
            match Self::read(row) {
                Ok(one) => read.push(one),
                Err(error) => {
                    return Err(LoadDbError::Row {
                        table: Self::NAME,
                        row: name_of(row, &columns)?,
                        why: error.to_string(),
                    });
                }
            }
        }
        Ok(read)
    }
}

/// `row` as a refusal names it: by the first two of its `columns`.
fn name_of(row: &Row<'_>, columns: &[&str]) -> rusqlite::Result<String> {
    let mut name = String::new();
    for (at, column) in columns.iter().take(2).enumerate() {
        let value = match row.get_ref(at)? {
            ValueRef::Integer(value) => value.to_string(),
            ValueRef::Text(text) => String::from_utf8_lossy(text).into_owned(),
            ValueRef::Null | ValueRef::Real(_) | ValueRef::Blob(_) => continue,
        };
        let comma = if name.is_empty() { "" } else { ", " };
        let _ = write!(name, "{comma}{column} {value}");
    }
    Ok(name)
}

/// Declares a table by its row: `Row "name" (id: Id) { columns }` for one whose rows
/// are named by an id, a type of its own that other tables' columns hold, and
/// `Row "name" (key "columns") { columns }` for one kept by its key, `""` for none.
macro_rules! table {
    ($(#[$doc:meta])* $row:ident $name:literal ($id:ident: $held:ident) { $($columns:tt)+ }) => {
        #[doc = concat!("The id of a row of `", $name, "`.")]
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub(crate) struct $held(pub i64);

        impl ToSql for $held {
            fn to_sql(&self, to: Assign<'_>) -> rusqlite::Result<()> {
                self.0.to_sql(to)
            }
        }

        impl FromSql for $held {
            fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
                value.as_i64().map(Self)
            }
        }

        impl Column for $held {
            const TYPE: &'static str = " INTEGER";
            const OF: &'static str = concat!(" REFERENCES ", $name, " (id)");
        }

        table!(@row $(#[$doc])* $row $name "" [["id", " INTEGER PRIMARY KEY", "", ""]] {
            /// Its id.
            $id: $held,
        } { $($columns)+ });
    };
    ($(#[$doc:meta])* $row:ident $name:literal (key $key:literal) { $($columns:tt)+ }) => {
        table!(@row $(#[$doc])* $row $name $key [] {} { $($columns)+ });
    };
    (@row $(#[$doc:meta])* $row:ident $name:literal $key:literal [$($first:expr)?]
        { $($(#[$its:meta])* $id:ident: $held:ty,)? }
        { $($(#[$about:meta])* $column:ident: $type:ty,)+ }) => {
        $(#[$doc])*
        #[derive(Debug)]
        pub(crate) struct $row {
            $($(#[$its])* pub $id: $held,)?
            $($(#[$about])* pub $column: $type,)+
        }

        impl Table for $row {
            const NAME: &'static str = $name;
            const KEY: &'static str = $key;
            const COLUMNS: &'static [[&'static str; 4]] = &[
                $($first,)?
                $([
                    stringify!($column),
                    <$type as Column>::TYPE,
                    <$type as Column>::NULL,
                    <$type as Column>::OF,
                ],)+
            ];

            fn values(&self) -> Vec<&dyn ToSql> {
                vec![$(&self.$id,)? $(&self.$column,)+]
            }

            fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
                let mut places = 0..;
                let mut next = || places.next().unwrap_or(usize::MAX);
                Ok(Self {
                    $($id: row.get(next())?,)?
                    $($column: row.get(next())?,)+
                })
            }
        }
    };
}
pub(crate) use table;
