---
name: project-notes
description: Writes and updates notes about a software project in the user's Obsidian vault, as many as the size of the project needs, with Mermaid diagrams and, for the big picture, an editable draw.io file. Use when the user says "project-notes", "document this project in Obsidian", "make notes of this repo", "update my project notes", or asks for a diagram of the project for their vault. Not for code comments, a README, or questions about Obsidian.
license: MIT
metadata:
  plugin: own-your-code
---

# Project notes

Notes that let the user find their way back into a project after three months. Short, true and linked. Write them in the language the user writes in, unless their vault clearly uses another one.

## 1. Find the vault

1. Use the vault the user names. Otherwise read the list of vaults in `obsidian.json`: `%APPDATA%\obsidian\` on Windows, `~/Library/Application Support/obsidian/` on macOS, `~/.config/obsidian/` on Linux. More than one vault: ask which.
2. Search the vault for a note with `repo:` in its properties that names this repository. If there is one, this is an update: use its folder and go to "Update".
3. Otherwise look at the top folders, suggest one place, and ask once. Do not reorganise the vault.

Vaults are often synced to other computers. Never copy secrets, credentials, customer data or internal addresses into a note. Say "the token comes from `API_TOKEN`", not what it is. If this looks like a repository of an employer and the vault is private, ask before writing.

## 2. Read before writing

Read the README, the manifest, the entry points, the configuration, the CI files and `.own-your-code.json`, then follow the most important path through the code from start to end. Everything in a note must come from something you read. Mark what you only assume with "unverified", or leave it out.

## 3. Choose the size

Take the smallest size that works. An empty heading is worse than no heading.

| Project | Notes |
|---|---|
| A script, or up to about 10 source files | One note with everything, one diagram |
| Up to about 60 files, one program | A main note, plus `Architecture`, plus one note for each part that is hard to understand, at most 4 |
| Bigger, or several services | A main note as a map, `Architecture`, one note for each service or module, `Data`, `Operations`. Start with the main note and the 5 most important ones, and ask before writing more |

Put the project's name in front of every file name, for example `Shop - Architecture.md`, because Obsidian links by name and every project has an "Architecture". Show the user the list of notes and diagrams you plan, and wait for a go-ahead if there are more than 3.

## 4. Write

The main note:

````markdown
---
repo: github.com/me/shop
commit: "1a2b3c4"
updated: 2026-12-28
tags: [project]
---

%% project-notes:start %%
> [!abstract] In one sentence
> What it does and for whom.

```mermaid
flowchart LR
    user["Customer"] --> api["API<br/>src/api"]
    api --> db[("Orders")]
```

## Run it
## How it works
## Decisions
What was chosen, instead of what, and why. Only decisions with a visible reason in code, commits or docs.
## Where it can hurt
> [!warning] High risk
> `src/refund.py`: moves money, and a retry pays twice.
## Map
- [[Shop - Architecture]]: the parts and how they talk
%% project-notes:end %%

## My notes
````

- Keep the quotes around `commit`. Without them, `1234567` or `12e4567` is read as a number.
- Point to code as `path/file.py`, `function()`. Leave out line numbers, they are wrong after the next commit.
- Link notes with `[[...]]` in both directions. No note without a link to the main note.
- Use callouts only for the summary, warnings and open questions.
- `## My notes` belongs to the user. Leave it empty, and suggest that they write there in their own words how the riskiest part works. That is what the `explain-back` skill is for.

## 5. Diagrams

A diagram has to answer one question. Write the question in the line above it.

| Question | Use |
|---|---|
| What are the parts, how does data flow? | Mermaid `flowchart` |
| Who calls whom, in which order? | Mermaid `sequenceDiagram` |
| Which tables, how are they connected? | Mermaid `erDiagram` |
| Which states can it be in? | Mermaid `stateDiagram-v2` |
| The whole system with zones, networks or cloud services, something to move around and present | draw.io |

**Mermaid** is the default, because Obsidian draws it without a plugin and it can be compared in git.

- At most about 12 boxes. More than that: split it, or show only the level above.
- Put labels in quotes, `api["API (v2)"]`, because brackets and slashes break it otherwise. Never call a box `end`.
- To make a box open a note, give it the name of the note and add `class` with `internal-link`: `A["Shop - Architecture"]` and `class A internal-link;`.
- Use the colours of the theme. Mark at most one thing, the high-risk part, with a `classDef`.

**draw.io**: at most one or two for a project, only from the second size on, or when the user asks.

1. Write `Shop - System.drawio` next to the notes, as plain XML that is not compressed:

```xml
<mxfile><diagram name="System"><mxGraphModel grid="1" gridSize="10"><root>
  <mxCell id="0"/><mxCell id="1" parent="0"/>
  <mxCell id="zone" value="Private network" style="swimlane;rounded=1;startSize=30;fillColor=#f5f5f5;strokeColor=#999999;fontColor=#333333;" vertex="1" parent="1">
    <mxGeometry x="240" y="40" width="440" height="200" as="geometry"/></mxCell>
  <mxCell id="user" value="Customer" style="rounded=1;whiteSpace=wrap;html=1;fillColor=#dae8fc;strokeColor=#6c8ebf;fontColor=#333333;" vertex="1" parent="1">
    <mxGeometry x="40" y="110" width="140" height="60" as="geometry"/></mxCell>
  <mxCell id="api" value="API" style="rounded=1;whiteSpace=wrap;html=1;fillColor=#d5e8d4;strokeColor=#82b366;fontColor=#333333;" vertex="1" parent="zone">
    <mxGeometry x="40" y="70" width="140" height="60" as="geometry"/></mxCell>
  <mxCell id="db" value="Orders" style="shape=cylinder3;whiteSpace=wrap;html=1;size=12;fillColor=#ffe6cc;strokeColor=#d79b00;fontColor=#333333;" vertex="1" parent="zone">
    <mxGeometry x="270" y="60" width="120" height="80" as="geometry"/></mxCell>
  <mxCell id="e1" value="HTTPS" style="edgeStyle=orthogonalEdgeStyle;rounded=1;html=1;" edge="1" parent="1" source="user" target="api">
    <mxGeometry relative="1" as="geometry"/></mxCell>
  <mxCell id="e2" style="edgeStyle=orthogonalEdgeStyle;rounded=1;html=1;" edge="1" parent="1" source="api" target="db">
    <mxGeometry relative="1" as="geometry"/></mxCell>
</root></mxGraphModel></diagram></mxfile>
```

   Everything sits on a grid of 10, with at least 60 between boxes so that arrows and their labels have room. A box in a zone has the zone as parent and counts its place from the corner of the zone. Every id is there once. Write `&` as `&amp;`, also in labels.

2. Obsidian does not show a `.drawio` file. If the draw.io desktop program is installed (`drawio`, on Windows `C:\Program Files\draw.io\draw.io.exe`, on macOS `/Applications/draw.io.app/Contents/MacOS/draw.io`), export a picture that stays editable, look at it, and put it in the note with `![[Shop - System.drawio.svg]]`:

   `drawio --export --format svg --embed-diagram --output "Shop - System.drawio.svg" "Shop - System.drawio"`

3. Without that program, do not pretend that the picture is there. Link the file, put a simple Mermaid version in the note, and tell the user once: they can open the file at app.diagrams.net, or install draw.io and run this skill again. Do not install programs or Obsidian plugins yourself.

## 6. Check

- Every `[[link]]` and `![[picture]]` has a file. Every path and function you name exists in the repository.
- Read each Mermaid block again for quotes and names. If `mmdc` is installed, let it draw them.
- The `.drawio` file is valid XML, and no two boxes overlap.

Then say in a few lines what you wrote and where, what is unverified, and which part is worth explaining back.

## Update

1. Read `commit:` in the main note and look at `git diff --stat <commit>..HEAD`. If that commit is gone, compare the notes with the code instead.
2. Change only the notes and diagrams that this touches, and only what is between `project-notes:start` and `project-notes:end`. What is outside belongs to the user. If they changed something inside, keep it when it is still true, and ask when it is not.
3. If the project has outgrown its size, split the longest note. If a part is gone, say which note is now empty and let the user delete it.
4. In a `.drawio` file, keep the ids and the places of the boxes that stay. The user may have moved them.
5. Write the new `commit:` and `updated:`.
