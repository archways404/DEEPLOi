"""Resolve a DEEPLOi release version from trusted GitHub event data."""
import argparse
import json
import re
import sys
import tomllib
from pathlib import Path

NUMBER = r"(?:0|[1-9][0-9]{0,8})"
VERSION = re.compile(rf"{NUMBER}\.{NUMBER}\.{NUMBER}(?:-rc\.{NUMBER})?")
VERSION_PREFIX = "Release version:"


def validate_version(value):
    if not VERSION.fullmatch(value):
        raise ValueError("Use a version such as 1.1.0 or 1.1.0-rc.1.")
    return value


def development_version(version, run_number):
    base = validate_version(version).partition("-")[0]
    if not re.fullmatch(r"[1-9][0-9]*", run_number):
        raise ValueError("The development build requires a positive workflow run number.")
    return f"{base}-dev.{run_number}"


def pull_request_version(body):
    matches = [
        line.strip()[len(VERSION_PREFIX):].strip()
        for line in (body or "").splitlines()
        if line.strip().startswith(VERSION_PREFIX)
    ]
    if len(matches) != 1:
        raise ValueError("Add one Release version: line to the release PR description.")
    return validate_version(matches[0])


def is_release_pr(pr, repository):
    return (
        pr["head"]["ref"] == "dev"
        and (pr["head"]["repo"] or {}).get("full_name", "").lower() == repository.lower()
        and pr["base"]["ref"] == "main"
    )


def merged_version(pull_requests, revision, repository):
    matching = [
        pr for pr in pull_requests
        if pr.get("merged_at") and pr["merge_commit_sha"] == revision and is_release_pr(pr, repository)
    ]
    if len(matching) > 1:
        raise ValueError("Multiple release PRs match this merge commit.")
    return pull_request_version(matching[0]["body"]) if matching else ""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    source = parser.add_subparsers(dest="source", required=True)
    source.add_parser("pr")
    dev = source.add_parser("dev")
    dev.add_argument("manifest", type=Path)
    dev.add_argument("run_number")
    tag = source.add_parser("tag")
    tag.add_argument("ref")
    merge = source.add_parser("merge")
    merge.add_argument("revision")
    merge.add_argument("repository")
    args = parser.parse_args()
    try:
        if args.source == "pr":
            version = pull_request_version(json.load(sys.stdin)["pull_request"]["body"])
        elif args.source == "dev":
            with args.manifest.open("rb") as manifest:
                version = development_version(tomllib.load(manifest)["package"]["version"], args.run_number)
        elif args.source == "tag":
            version = validate_version(args.ref.removeprefix("v"))
        else:
            version = merged_version(json.load(sys.stdin), args.revision, args.repository)
        print(version)
    except ValueError as error:
        parser.exit(1, f"Release version: {error}\n")


if __name__ == "__main__":
    main()
