await knex.raw(`SELECT * FROM users WHERE id = ${id}`);
