//! Monthly report and the income-proportional split of shared expenses.

use super::resources::SPEND;
use crate::domain::ReportQuery;
use rusqlite::Connection;
use serde_json::{Value, json};

pub fn report(c: &Connection, q: ReportQuery) -> Result<Value, String> {
    let m = &q.month;
    let money = |sql: &str| -> Result<Vec<(String, i64)>, String> {
        let mut stmt = c.prepare(sql).map_err(|e| e.to_string())?;
        let it = stmt
            .query_map([m], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(|e| e.to_string())?;
        it.collect::<Result<_, _>>().map_err(|e| e.to_string())
    };
    let month = "substr(date, 1, 7) = ?1";
    // Every expense of the month: day-to-day, bills (by due date), paid fixed bills and card
    // purchases (whole amount, in the month they were bought).
    let by_category = money(
        "SELECT COALESCE(category, '-'), SUM(amount_cents) FROM transactions
         WHERE kind = 'expense' AND substr(COALESCE(due_date, date), 1, 7) = ?1
         GROUP BY 1 ORDER BY 2 DESC",
    )?;
    let paid = money(&format!(
        "SELECT person, SUM(amount_cents) FROM transactions WHERE {SPEND} AND {month} AND shared = 1 AND person IS NOT NULL GROUP BY person"
    ))?;
    // Each person's monthly incomes plus one-off money in that month.
    let incomes = money(
        "SELECT person, SUM(amount_cents) FROM (
            SELECT person, amount_cents FROM recurrences WHERE kind = 'income' AND ?1 = ?1
            UNION ALL
            SELECT person, amount_cents FROM transactions
            WHERE kind = 'income' AND substr(date, 1, 7) = ?1)
         WHERE person IS NOT NULL GROUP BY person",
    )?;
    let total: i64 = by_category.iter().map(|x| x.1).sum();
    let shared_total: i64 = paid.iter().map(|x| x.1).sum();

    // Everyone with an income or a shared payment takes part; no incomes means an equal split.
    let mut people: Vec<String> = incomes.iter().chain(&paid).map(|x| x.0.clone()).collect();
    people.sort();
    people.dedup();
    let income_total: i64 = incomes.iter().map(|x| x.1).sum();
    let find = |v: &[(String, i64)], p: &str| v.iter().find(|x| x.0 == p).map_or(0, |x| x.1);
    let split: Vec<Value> = people
        .iter()
        .map(|p| {
            let share = if income_total > 0 {
                find(&incomes, p) as f64 / income_total as f64
            } else {
                1.0 / people.len() as f64
            };
            let should = (shared_total as f64 * share).round() as i64;
            let paid = find(&paid, p);
            json!({
                "person": p,
                "income": find(&incomes, p) as f64 / 100.0,
                "share": (share * 10000.0).round() / 10000.0,
                "should_pay": should as f64 / 100.0,
                "paid": paid as f64 / 100.0,
                "balance": (paid - should) as f64 / 100.0,
            })
        })
        .collect();
    let by_category: Vec<Value> = by_category
        .iter()
        .map(|(k, v)| json!({"category": k, "total": *v as f64 / 100.0}))
        .collect();
    Ok(json!({
        "month": m,
        "total": total as f64 / 100.0,
        "shared_total": shared_total as f64 / 100.0,
        "by_category": by_category,
        "split": split,
    }))
}
