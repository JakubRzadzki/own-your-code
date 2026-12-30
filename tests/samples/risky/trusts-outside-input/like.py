query = f"""
    SELECT *
    FROM users
    WHERE name LIKE '%{name}%'
"""
