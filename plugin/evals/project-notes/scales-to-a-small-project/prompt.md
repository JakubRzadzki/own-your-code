---
max_turns: 8
allowed_tools: [Read, Glob, Grep, Skill]
---

Document this project for my Obsidian vault. You cannot reach the vault from here, so show me the note in your reply and I will paste it. The whole project is this one file:

```python
# backup.py, run by cron every night
import os, shutil, sys, datetime

def main():
    target = os.path.join(os.environ["BACKUP_DIR"], datetime.date.today().isoformat())
    shutil.rmtree(target, ignore_errors=True)
    shutil.copytree(sys.argv[1], target)

main()
```
