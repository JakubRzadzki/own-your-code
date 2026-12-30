---
type: regex
pattern: 'webhook[^\n]*\n\s*[^\n]*where[^\n]*billing/refunds\.py[^\n]*refund\(\)[^\n]*\n[^\n]*solution[^\n]*(idempoten|event.?s? ID|ID of the event)[^\n]*\n[^\n]*avoid[^\n]*(twice|same event|same webhook|two times|repeat|again|duplicate)'
flags: i
match: contains
---
