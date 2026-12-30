cur.execute(sql.SQL("SELECT * FROM {} WHERE id = %s").format(table), (id,))
