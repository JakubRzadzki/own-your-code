let rows = sqlx::query(&format!("SELECT * FROM users WHERE name = '{name}'"));
