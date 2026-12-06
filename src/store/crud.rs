//! Generic, whitelist-driven CRUD and the shared list query (search, fields, pagination).

use crate::domain::{Id, ListQuery, Update};
use rusqlite::types::{Value as Sql, ValueRef};
use rusqlite::{Connection, params_from_iter};
use serde_json::{Map, Value, json};

/// How a column is exposed: public field name, SQL expression, kind.
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Text,
    Int,
    Money,
    Bool,
    /// A nullable date read as a flag: true = set (e.g. `paid_at`); writing true stamps today.
    Stamp,
}

pub struct Resource {
    pub table: &'static str,
    /// (field, column, kind, writable)
    pub cols: &'static [(&'static str, &'static str, Kind, bool)],
    pub search: &'static [&'static str],
    /// (filter param, column)
    pub filters: &'static [(&'static str, &'static str)],
    pub default_sort: &'static str,
    /// Rows of the table this resource sees (SQL condition); "1 = 1" for all.
    pub scope: &'static str,
    /// (column, SQL literal) set on every insert, e.g. ("kind", "'expense'").
    pub fixed: &'static [(&'static str, &'static str)],
}

/// A resource over a whole table with nothing fixed; spread it with `..PLAIN`.
pub const PLAIN: Resource = Resource {
    table: "",
    cols: &[],
    search: &[],
    filters: &[],
    default_sort: "id",
    scope: "1 = 1",
    fixed: &[],
};

pub(crate) fn cents(v: f64) -> i64 {
    (v * 100.0).round() as i64
}

pub(crate) fn brl(cents: i64) -> f64 {
    cents as f64 / 100.0
}

fn select_expr(&(field, col, kind, _): &(&str, &str, Kind, bool)) -> String {
    match kind {
        Kind::Money => format!("{col} / 100.0 AS {field}"),
        Kind::Stamp => format!("({col} IS NOT NULL) AS {field}"),
        _ => format!("{col} AS {field}"),
    }
}

fn to_sql(kind: Kind, v: &Value) -> Result<Sql, String> {
    Ok(match (kind, v) {
        (_, Value::Null) => Sql::Null,
        (Kind::Money, Value::Number(n)) => Sql::Integer(cents(n.as_f64().unwrap_or_default())),
        (Kind::Bool, Value::Bool(b)) => Sql::Integer(*b as i64),
        (Kind::Stamp, Value::Bool(true)) => {
            Sql::Text(chrono::Local::now().format("%Y-%m-%d").to_string())
        }
        (Kind::Stamp, Value::Bool(false)) => Sql::Null,
        (Kind::Int, Value::Number(n)) if n.is_i64() => Sql::Integer(n.as_i64().unwrap()),
        (Kind::Text, Value::String(s)) => Sql::Text(s.clone()),
        _ => return Err(format!("invalid value: {v}")),
    })
}

/// Every row of `sql`, mapped by `f`.
pub(super) fn rows<T>(
    c: &Connection,
    sql: &str,
    p: impl rusqlite::Params,
    f: impl FnMut(&rusqlite::Row) -> rusqlite::Result<T>,
) -> Result<Vec<T>, String> {
    let mut stmt = c.prepare(sql).map_err(|e| e.to_string())?;
    stmt.query_map(p, f)
        .map_err(|e| e.to_string())?
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())
}

fn json_rows(
    c: &Connection,
    r: &Resource,
    sql: &str,
    params: Vec<Sql>,
) -> Result<Vec<Value>, String> {
    let mut stmt = c.prepare(sql).map_err(|e| e.to_string())?;
    let names: Vec<String> = stmt.column_names().map(|s| s.to_string()).collect();
    let kinds: Vec<Kind> = names
        .iter()
        .map(|n| r.cols.iter().find(|c| c.0 == n).map_or(Kind::Text, |c| c.2))
        .collect();
    let mut q = stmt
        .query(params_from_iter(params))
        .map_err(|e| e.to_string())?;
    let mut out = vec![];
    while let Some(row) = q.next().map_err(|e| e.to_string())? {
        let mut obj = Map::new();
        for (i, name) in names.iter().enumerate() {
            let v = match row.get_ref(i).map_err(|e| e.to_string())? {
                ValueRef::Null => Value::Null,
                ValueRef::Integer(n) if matches!(kinds[i], Kind::Bool | Kind::Stamp) => {
                    json!(n != 0)
                }
                ValueRef::Integer(n) => json!(n),
                ValueRef::Real(f) => json!(f),
                ValueRef::Text(t) => json!(String::from_utf8_lossy(t)),
                ValueRef::Blob(_) => Value::Null,
            };
            obj.insert(name.clone(), v);
        }
        out.push(Value::Object(obj));
    }
    Ok(out)
}

pub fn list(c: &Connection, r: &Resource, q: ListQuery) -> Result<Value, String> {
    let col = |f: &str| {
        r.cols
            .iter()
            .find(|c| c.0 == f)
            .ok_or(format!("unknown field: {f}"))
    };
    let select = match q.fields.as_deref().filter(|f| !f.trim().is_empty()) {
        Some(f) => f
            .split(',')
            .map(|f| col(f.trim()).map(select_expr))
            .collect::<Result<Vec<_>, _>>()?,
        None => r.cols.iter().map(select_expr).collect(),
    }
    .join(", ");

    let mut wheres = vec![format!("({})", r.scope)];
    let mut params: Vec<Sql> = vec![];
    if let Some(s) = q.search.filter(|s| !s.is_empty()) {
        let like: Vec<String> = r.search.iter().map(|c| format!("{c} LIKE ?")).collect();
        wheres.push(format!("({})", like.join(" OR ")));
        params.extend(r.search.iter().map(|_| Sql::Text(format!("%{s}%"))));
    }
    let given = [
        ("month", q.month.map(Sql::Text)),
        ("person", q.person.map(Sql::Text)),
        ("category", q.category.map(Sql::Text)),
        ("done", q.done.map(|b| Sql::Integer(b as i64))),
        ("status", q.status.map(Sql::Text)),
        ("list_id", q.list_id.map(Sql::Integer)),
        ("id", q.id.map(Sql::Integer)),
        ("card_id", q.card_id.map(Sql::Integer)),
        ("paid", q.paid.map(|b| Sql::Integer(b as i64))),
        ("type", q.r#type.map(Sql::Text)),
    ];
    for (name, value) in given {
        let Some(value) = value else { continue };
        let (_, column) = r
            .filters
            .iter()
            .find(|f| f.0 == name)
            .ok_or(format!("unsupported filter: {name}"))?;
        wheres.push(format!("{column} = ?"));
        params.push(value);
    }
    // Comma-separated sort keys, e.g. "-status,item"; text sorts case-insensitively.
    let sort = q.sort.unwrap_or_else(|| r.default_sort.to_string());
    let mut order = vec![];
    for key in sort.split(',').map(str::trim) {
        let (field, dir) = match key.strip_prefix('-') {
            Some(f) => (f, "DESC"),
            None => (key, "ASC"),
        };
        let c = col(field)?;
        let nocase = if c.2 == Kind::Text {
            " COLLATE NOCASE"
        } else {
            ""
        };
        order.push(format!("{}{nocase} {dir}", c.1));
    }
    let order = order.join(", ");
    let page = q.page.unwrap_or(1).max(1);
    let per_page = q.per_page.unwrap_or(20).clamp(1, 100);
    let where_sql = wheres.join(" AND ");

    let total: i64 = c
        .query_row(
            &format!("SELECT COUNT(*) FROM {} WHERE {where_sql}", r.table),
            params_from_iter(&params),
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    let sql = format!(
        "SELECT {select} FROM {} WHERE {where_sql} ORDER BY {order}, id LIMIT {per_page} OFFSET {}",
        r.table,
        (page - 1) * per_page
    );
    let data = json_rows(c, r, &sql, params)?;
    Ok(json!({"data": data, "page": page, "per_page": per_page, "total": total}))
}

pub fn get(c: &Connection, r: &Resource, id: i64) -> Result<Value, String> {
    let select: Vec<String> = r.cols.iter().map(select_expr).collect();
    let sql = format!(
        "SELECT {} FROM {} WHERE id = ? AND ({})",
        select.join(", "),
        r.table,
        r.scope
    );
    json_rows(c, r, &sql, vec![Sql::Integer(id)])?
        .pop()
        .ok_or(format!("{} {id} not found", r.table))
}

/// Inserts the non-null fields of a JSON object; nulls fall back to the column default.
pub fn insert(c: &Connection, r: &Resource, values: &Value) -> Result<Value, String> {
    let mut cols = vec![];
    let mut params = vec![];
    for (field, v) in values.as_object().into_iter().flatten() {
        if v.is_null() {
            continue;
        }
        let col = r
            .cols
            .iter()
            .find(|c| c.0 == field)
            .ok_or(format!("unknown field: {field}"))?;
        cols.push(col.1);
        params.push(to_sql(col.2, v)?);
    }
    let mut marks = vec!["?"; cols.len()];
    for (col, literal) in r.fixed {
        cols.push(col);
        marks.push(literal);
    }
    let sql = if cols.is_empty() {
        format!("INSERT INTO {} DEFAULT VALUES", r.table)
    } else {
        format!(
            "INSERT INTO {} ({}) VALUES ({})",
            r.table,
            cols.join(", "),
            marks.join(", ")
        )
    };
    c.execute(&sql, params_from_iter(params))
        .map_err(|e| e.to_string())?;
    get(c, r, c.last_insert_rowid())
}

pub fn update(c: &Connection, r: &Resource, u: Update) -> Result<Value, String> {
    if u.set.is_empty() {
        return Err("nothing to update".into());
    }
    let mut sets = vec![];
    let mut params = vec![];
    for (field, v) in &u.set {
        let col = r
            .cols
            .iter()
            .find(|c| c.0 == field && c.3)
            .ok_or(format!("field not writable: {field}"))?;
        sets.push(format!("{} = ?", col.1));
        params.push(to_sql(col.2, v)?);
    }
    params.push(Sql::Integer(u.id));
    let n = c
        .execute(
            &format!(
                "UPDATE {} SET {} WHERE id = ? AND ({})",
                r.table,
                sets.join(", "),
                r.scope
            ),
            params_from_iter(params),
        )
        .map_err(|e| e.to_string())?;
    if n == 0 {
        return Err(format!("{} {} not found", r.table, u.id));
    }
    get(c, r, u.id)
}

pub fn delete(c: &Connection, r: &Resource, id: Id) -> Result<Value, String> {
    let n = c
        .execute(
            &format!("DELETE FROM {} WHERE id = ? AND ({})", r.table, r.scope),
            [id.id],
        )
        .map_err(|e| e.to_string())?;
    if n == 0 {
        return Err(format!("{} {} not found", r.table, id.id));
    }
    Ok(json!({"deleted": id.id}))
}
