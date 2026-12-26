#!/usr/bin/env python3
"""Saves the player reports that need sorting to a file for the report reader.

    python3 scripts/fetch-reports.py OUT.json

For docs/TRIAGE.md. Strangers write reports, so nothing they wrote is printed:
only issue numbers, labels and counts. The file is for the `report-reader`
agent (.claude/agents/report-reader.md), which can do nothing but read it.
Reads from GitHub with `gh api`; changes nothing there.
"""

import json
import re
import subprocess
import sys
from pathlib import Path



def repo_name():
    """The repository as this checkout calls it. A cloud thread attached before the
    rename from STEPcraft may only use the old name, and GitHub accepts both."""
    url = subprocess.run(
        ["git", "-C", str(Path(__file__).parent), "remote", "get-url", "origin"],
        capture_output=True, text=True, check=False,
    ).stdout.strip()
    match = re.search(r"/(leecyrille/(?:stepcraft|stepstream))(?:\.git)?/?$", url, re.IGNORECASE)
    return match.group(1) if match else "leecyrille/StepStream"


REPO = repo_name()
PRIORITIES = {"P0", "P1", "P2", "P3"}
WAITING = "needs info"
TEXT_MAX = 8000  # characters of a report or comment kept
COMMENTS_MAX = 20  # latest comments kept


def api(path):
    """Every page of a list."""
    out = []
    for page in range(1, 100):
        sep = "&" if "?" in path else "?"
        r = subprocess.run(
            ["gh", "api", f"repos/{REPO}/{path}{sep}per_page=100&page={page}"],
            capture_output=True, text=True, check=True,
        )
        part = json.loads(r.stdout)
        out += part
        if len(part) < 100:
            break
    return out


def cut(text):
    text = text or ""
    return text if len(text) <= TEXT_MAX else text[:TEXT_MAX] + "\n[cut here]"


def labels(issue):
    return sorted(x["name"] for x in issue["labels"])


def is_new(issue, comments, waiting_since):
    """No priority yet, or an answer came after `needs info` was added."""
    names = set(labels(issue))
    if not names & PRIORITIES and WAITING not in names:
        return True
    author = issue["user"]["login"]
    return WAITING in names and any(
        c["user"]["login"] == author and c["created_at"] > waiting_since
        for c in comments
    )


def main(out):
    issues = [i for i in api("issues?state=open") if "pull_request" not in i]
    new, others = [], []
    for i in issues:
        comments = api(f"issues/{i['number']}/comments") if i["comments"] else []
        since = ""
        if WAITING in labels(i):
            events = api(f"issues/{i['number']}/events")
            since = max(
                (e["created_at"] for e in events
                 if e["event"] == "labeled" and e["label"]["name"] == WAITING),
                default="",
            )
        if is_new(i, comments, since):
            new.append({
                "number": i["number"],
                "title": cut(i["title"]),
                "body": cut(i["body"]),
                "comments": [
                    {"by_reporter": c["user"]["login"] == i["user"]["login"],
                     "body": cut(c["body"])}
                    for c in comments[-COMMENTS_MAX:]
                ],
            })
            print(f"#{i['number']} labels={labels(i)} comments={len(comments)}")
        else:
            others.append({"number": i["number"], "title": cut(i["title"])})
    with open(out, "w", encoding="utf-8") as f:
        json.dump({"reports": new, "already_sorted": others}, f, indent=1)
    print(f"{len(new)} to sort, {len(others)} already sorted")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    main(sys.argv[1])
