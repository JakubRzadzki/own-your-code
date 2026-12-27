"""Copy the skills to where your agent looks for them. For Kiro, also add the commit reminder.

python install.py kiro                      # for you, in every project
python install.py kiro --project ../repo    # for one repository, to commit and share

Claude Code and Copilot can install this repository as a plugin instead (see README).
"""

from __future__ import annotations

import argparse
import json
import shutil
import sys
from pathlib import Path

SKILLS = Path(__file__).resolve().parent / "plugin/skills"

# agent: (folder in your home directory, folder in a repository)
TARGETS = {
    "copilot": (".copilot/skills", ".github/skills"),
    "kiro": (".kiro/skills", ".kiro/skills"),
    "agents": (".agents/skills", ".agents/skills"),  # Codex, Gemini CLI, OpenCode and others
}


def install_skills(agent: str, project: Path | None) -> None:
    home_folder, project_folder = TARGETS[agent]
    target = project / project_folder if project else Path.home() / home_folder

    for skill in sorted(SKILLS.iterdir()):
        destination = target / skill.name
        existing = destination / "SKILL.md"
        # Never overwrite somebody else's skill that happens to have the same name.
        if existing.exists() and "plugin: own-your-code" not in existing.read_text("utf-8"):
            print(f"{agent}: skipped {destination}, a different skill is already there")
            continue
        shutil.copytree(
            skill, destination, dirs_exist_ok=True, ignore=shutil.ignore_patterns("__pycache__")
        )
        print(f"{agent}: {destination}")


def install_kiro_reminder(project: Path | None) -> None:
    script = ".kiro/skills/explain-back/scripts/remind.py"
    if project:
        command = f"python3 {script}"  # shared with the team, so no paths from this computer
    else:
        command = f'"{sys.executable}" "{Path.home() / script}"'

    hook = {
        "version": "v1",
        "hooks": [
            {
                "name": "own-your-code",
                "description": "Reminds you once before committing high-risk code",
                "trigger": "PreToolUse",
                "matcher": "shell",
                "action": {"type": "command", "command": command},
                "timeout": 15,
            }
        ],
    }
    file = (project or Path.home()) / ".kiro/hooks/own-your-code.json"
    file.parent.mkdir(parents=True, exist_ok=True)
    file.write_text(json.dumps(hook, indent=2) + "\n", "utf-8")
    print(f"kiro: {file}")


def main() -> None:
    parser = argparse.ArgumentParser(description="Install the own-your-code skills.")
    parser.add_argument("agents", nargs="+", choices=sorted(TARGETS))
    parser.add_argument("--project", type=Path, help="install into this repository instead of home")
    args = parser.parse_args()

    if args.project and not args.project.is_dir():
        parser.error(f"no such folder: {args.project}")
    for agent in args.agents:
        install_skills(agent, args.project)
        if agent == "kiro":
            install_kiro_reminder(args.project)


if __name__ == "__main__":
    main()
