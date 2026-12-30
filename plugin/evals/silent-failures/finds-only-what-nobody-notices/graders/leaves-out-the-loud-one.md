---
type: regex
pattern: '^\s*\|\s*\**\d+\**\s*\|[^\n]*(FileNotFoundError|(no|missing) (exchange )?rates? file|rates? file (is |does |that is )?(missing|not exist))'
flags: im
match: not_contains
---
