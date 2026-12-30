val query = em.createNativeQuery("SELECT * FROM users WHERE name = '$name'")
