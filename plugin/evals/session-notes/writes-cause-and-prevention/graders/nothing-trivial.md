---
type: regex
pattern: '^\s*(#+\s|\d+[.)]\s|[-*|]\s*\**(what|where|solution|avoid)\b).*\b(typos?|imports?)\b|^\s*\*\*[^*\n]*\b(typos?|imports?)\b'
flags: im
match: not_contains
---
