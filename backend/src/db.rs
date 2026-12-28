//! A thin layer over D1 that also adds up what each request costs.
use crate::error::{ApiError, Res};
use serde::de::DeserializeOwned;
use std::cell::Cell;
use worker::{D1Database, D1PreparedStatement, D1Result, wasm_bindgen::JsValue};

pub enum V<'a> {
    I(i64),
    S(&'a str),
    O(Option<&'a str>),
    N,
}

impl V<'_> {
    fn js(&self) -> JsValue {
        match self {
            // D1 doesn't take BigInt. Every number used here is far below 2^53.
            V::I(n) => JsValue::from_f64(*n as f64),
            V::S(s) | V::O(Some(s)) => JsValue::from_str(s),
            V::O(None) | V::N => JsValue::NULL,
        }
    }
}

pub fn opt(n: Option<i64>) -> V<'static> {
    n.map_or(V::N, V::I)
}

pub struct Db {
    d1: D1Database,
    pub rows_read: Cell<usize>,
    pub rows_written: Cell<usize>,
}

impl Db {
    pub fn new(d1: D1Database) -> Self {
        Self { d1, rows_read: Cell::new(0), rows_written: Cell::new(0) }
    }

    /// The only way to build a query: values are always bound, never pasted in.
    pub fn stmt(&self, sql: &str, values: &[V]) -> Res<D1PreparedStatement> {
        let values: Vec<JsValue> = values.iter().map(V::js).collect();
        Ok(self.d1.prepare(sql).bind(&values)?)
    }

    fn count(&self, result: &D1Result) {
        if let Ok(Some(meta)) = result.meta() {
            self.rows_read.set(self.rows_read.get() + meta.rows_read.unwrap_or(0));
            self.rows_written.set(self.rows_written.get() + meta.rows_written.unwrap_or(0));
        }
    }

    pub async fn all<T: DeserializeOwned>(&self, sql: &str, values: &[V<'_>]) -> Res<Vec<T>> {
        let result = self.stmt(sql, values)?.all().await?;
        self.count(&result);
        rows(&result)
    }

    pub async fn first<T: DeserializeOwned>(&self, sql: &str, values: &[V<'_>]) -> Res<Option<T>> {
        Ok(self.all(sql, values).await?.into_iter().next())
    }

    /// Runs everything in one transaction: all of it happens, or none of it.
    pub async fn batch(&self, statements: Vec<D1PreparedStatement>) -> Res<Vec<D1Result>> {
        let results = self.d1.batch(statements).await?;
        for result in &results {
            self.count(result);
            if let Some(error) = result.error() {
                return Err(worker::Error::RustError(error).into());
            }
        }
        Ok(results)
    }
}

pub fn rows<T: DeserializeOwned>(result: &D1Result) -> Res<Vec<T>> {
    result.results().map_err(|e| ApiError::internal(&format!("row shape: {e}")))
}
