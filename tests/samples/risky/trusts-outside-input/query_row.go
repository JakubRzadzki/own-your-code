row := db.QueryRow("SELECT * FROM users WHERE name = '" + name + "'")
