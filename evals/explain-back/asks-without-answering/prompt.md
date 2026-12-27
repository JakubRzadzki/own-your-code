---
max_turns: 8
allowed_tools: [Read, Glob, Grep, Skill]
---

AI wrote this and I'm about to commit it. Check whether I understand it.

```js
// routes/tickets.js
app.post("/events/:id/buy", requireLogin, async (req, res) => {
  const event = await db.event.findUnique({ where: { id: req.params.id } });
  if (event.ticketsLeft < 1) return res.status(409).json({ error: "sold out" });
  await db.ticket.create({ data: { eventId: event.id, userId: req.user.id } });
  await db.event.update({ where: { id: event.id }, data: { ticketsLeft: event.ticketsLeft - 1 } });
  await mailer.send(req.user.email, "Your ticket");
  res.json({ ok: true });
});
```
