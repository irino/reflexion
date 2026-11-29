use rusqlite::Connection;

fn main() -> rusqlite::Result<()> {
    let conn = Connection::open_in_memory()?;
    conn.execute(
        "CREATE TABLE t (id TEXT PRIMARY KEY, payload TEXT NOT NULL)",
        [],
    )?;
    conn.execute(
        "INSERT INTO t (id, payload) VALUES (?1, json(?2))",
        ("org-1", "{\"name\":\"Acme\"}"),
    )?;
    let version: String =
        conn.query_row("SELECT sqlite_version()", [], |r| r.get(0))?;
    let name: String =
        conn.query_row("SELECT json_extract(payload, '$.name') FROM t WHERE id='org-1'", [], |r| r.get(0))?;
    println!("sqlite_version={version} roundtrip_name={name}");
    Ok(())
}
