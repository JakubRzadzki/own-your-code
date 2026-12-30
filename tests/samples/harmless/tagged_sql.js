const rows = await sql`SELECT * FROM users WHERE id = ${id}`;
await prisma.$queryRaw`SELECT * FROM users WHERE id = ${id}`;
