var users = db.Users.FromSqlRaw($"SELECT * FROM users WHERE name = '{name}'");
