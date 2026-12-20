use std::{
    ffi::{CStr, CString, c_char, c_int, c_void},
    path::Path,
    ptr,
};

type Handle = *mut c_void;
pub type Result<T> = std::result::Result<T, String>;

// Pull in the bundled SQLite symbols for the C bindings below.
#[cfg(mobile)]
use libsqlite3_sys as _;

#[cfg_attr(windows, link(name = "winsqlite3"))]
#[cfg_attr(all(desktop, not(windows)), link(name = "sqlite3"))]
unsafe extern "C" {
    fn sqlite3_open(filename: *const c_char, db: *mut Handle) -> c_int;
    fn sqlite3_close(db: Handle) -> c_int;
    fn sqlite3_errmsg(db: Handle) -> *const c_char;
    fn sqlite3_busy_timeout(db: Handle, milliseconds: c_int) -> c_int;
    fn sqlite3_exec(
        db: Handle,
        sql: *const c_char,
        callback: Option<
            unsafe extern "C" fn(Handle, c_int, *mut *mut c_char, *mut *mut c_char) -> c_int,
        >,
        data: Handle,
        error: *mut *mut c_char,
    ) -> c_int;
    fn sqlite3_prepare_v2(
        db: Handle,
        sql: *const c_char,
        size: c_int,
        stmt: *mut Handle,
        tail: *mut *const c_char,
    ) -> c_int;
    fn sqlite3_finalize(stmt: Handle) -> c_int;
    fn sqlite3_bind_int64(stmt: Handle, index: c_int, value: i64) -> c_int;
    fn sqlite3_bind_null(stmt: Handle, index: c_int) -> c_int;
    fn sqlite3_bind_text(
        stmt: Handle,
        index: c_int,
        value: *const u8,
        size: c_int,
        destructor: Option<unsafe extern "C" fn(Handle)>,
    ) -> c_int;
    fn sqlite3_step(stmt: Handle) -> c_int;
    fn sqlite3_column_int64(stmt: Handle, column: c_int) -> i64;
    fn sqlite3_column_text(stmt: Handle, column: c_int) -> *const u8;
    fn sqlite3_column_bytes(stmt: Handle, column: c_int) -> c_int;
    fn sqlite3_column_type(stmt: Handle, column: c_int) -> c_int;
    fn sqlite3_last_insert_rowid(db: Handle) -> i64;
}

pub struct Db(Handle);

pub enum Value<'a> {
    Int(i64),
    Text(&'a str),
    Null,
}

pub struct Row<'a>(&'a Statement);
struct Statement(Handle);

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        let path = CString::new(path.to_str().ok_or("数据库路径不是有效的 UTF-8")?)
            .map_err(|error| error.to_string())?;
        let mut handle = ptr::null_mut();
        let status = unsafe { sqlite3_open(path.as_ptr(), &mut handle) };
        let db = Self(handle);
        db.check(status)?;
        db.check(unsafe { sqlite3_busy_timeout(db.0, 5000) })?;
        db.batch("PRAGMA foreign_keys = ON;")?;
        Ok(db)
    }

    fn check(&self, status: c_int) -> Result<()> {
        if status == 0 {
            return Ok(());
        }
        if self.0.is_null() {
            return Err(format!("SQLite 错误 {status}"));
        }
        let error = unsafe { CStr::from_ptr(sqlite3_errmsg(self.0)) };
        Err(error.to_string_lossy().into_owned())
    }

    pub fn batch(&self, sql: &str) -> Result<()> {
        let sql = CString::new(sql).map_err(|error| error.to_string())?;
        self.check(unsafe {
            sqlite3_exec(self.0, sql.as_ptr(), None, ptr::null_mut(), ptr::null_mut())
        })
    }

    pub fn transaction<T>(&self, run: impl FnOnce() -> Result<T>) -> Result<T> {
        self.batch("BEGIN IMMEDIATE")?;
        let result = run().and_then(|value| {
            self.batch("COMMIT")?;
            Ok(value)
        });
        if result.is_err() {
            let _ = self.batch("ROLLBACK");
        }
        result
    }

    pub fn query<T>(
        &self,
        sql: &str,
        values: &[Value<'_>],
        read: impl Fn(Row<'_>) -> T,
    ) -> Result<Vec<T>> {
        let sql = CString::new(sql).map_err(|error| error.to_string())?;
        let mut stmt = Statement(ptr::null_mut());
        self.check(unsafe {
            sqlite3_prepare_v2(self.0, sql.as_ptr(), -1, &mut stmt.0, ptr::null_mut())
        })?;
        for (index, value) in values.iter().enumerate() {
            let index = index as c_int + 1;
            let status = unsafe {
                match value {
                    Value::Int(value) => sqlite3_bind_int64(stmt.0, index, *value),
                    // SQLite borrows this text until stmt is finalized, before values go out of scope.
                    Value::Text(value) => {
                        let size =
                            c_int::try_from(value.len()).map_err(|_| "文本超出 SQLite 长度限制")?;
                        sqlite3_bind_text(stmt.0, index, value.as_ptr(), size, None)
                    }
                    Value::Null => sqlite3_bind_null(stmt.0, index),
                }
            };
            self.check(status)?;
        }
        let mut rows = Vec::new();
        loop {
            match unsafe { sqlite3_step(stmt.0) } {
                100 => rows.push(read(Row(&stmt))),
                101 => return Ok(rows),
                status => {
                    self.check(status)?;
                    return Err("SQLite 返回了未知的执行状态".into());
                }
            }
        }
    }

    pub fn execute(&self, sql: &str, values: &[Value<'_>]) -> Result<()> {
        self.query(sql, values, |_| ()).map(|_| ())
    }

    pub fn inserted_id(&self) -> i64 {
        unsafe { sqlite3_last_insert_rowid(self.0) }
    }
}

impl Row<'_> {
    pub fn int(&self, column: c_int) -> i64 {
        unsafe { sqlite3_column_int64(self.0.0, column) }
    }

    pub fn optional_int(&self, column: c_int) -> Option<i64> {
        (unsafe { sqlite3_column_type(self.0.0, column) } != 5).then(|| self.int(column))
    }

    pub fn text(&self, column: c_int) -> Option<String> {
        unsafe {
            let bytes = sqlite3_column_text(self.0.0, column);
            if bytes.is_null() {
                return None;
            }
            let len = sqlite3_column_bytes(self.0.0, column) as usize;
            Some(String::from_utf8_lossy(std::slice::from_raw_parts(bytes, len)).into_owned())
        }
    }
}

impl Drop for Db {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { sqlite3_close(self.0) };
        }
    }
}

impl Drop for Statement {
    fn drop(&mut self) {
        unsafe { sqlite3_finalize(self.0) };
    }
}
