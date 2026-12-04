#!/usr/bin/env bash
# brings the fork's main up to date with ryukeicii/Mochy-Desktop, then rebases the current feature branch onto it

set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

UPSTREAM_URL="https://github.com/ryukeicii/Mochy-Desktop.git"
UPSTREAM_REMOTE="upstream"
UPSTREAM_BRANCH="upstream/main"
MAIN_BRANCH="main"

# the fork keeps upstream as a read-only remote, so pulling is one command
if ! git remote get-url "$UPSTREAM_REMOTE" >/dev/null 2>&1; then
  echo "Adding $UPSTREAM_REMOTE remote -> $UPSTREAM_URL"
  git remote add "$UPSTREAM_REMOTE" "$UPSTREAM_URL"
else
  existing="$(git remote get-url "$UPSTREAM_REMOTE")"
  if [ "$existing" != "$UPSTREAM_URL" ]; then
    echo "note: $UPSTREAM_REMOTE points at $existing (expected $UPSTREAM_URL)" >&2
  fi
fi

echo "Fetching $UPSTREAM_REMOTE..."
git fetch "$UPSTREAM_REMOTE" --prune

# rebasing or merging over uncommitted work loses it, so stop before touching anything
if [ -n "$(git status --porcelain)" ]; then
  echo >&2
  echo "error: the working tree has uncommitted changes." >&2
  echo "Commit or stash them first, then run this script again:" >&2
  echo "  git stash push -u -m 'before upstream sync'" >&2
  echo >&2
  git status --short >&2
  exit 1
fi

CURRENT_BRANCH="$(git symbolic-ref --quiet --short HEAD)" || {
  echo "error: HEAD is detached. Check out main or a feature branch first." >&2
  exit 1
}

OLD_MAIN="$(git rev-parse --short "$MAIN_BRANCH")"

if [ "$CURRENT_BRANCH" = "$MAIN_BRANCH" ]; then
  echo "Fast-forwarding $MAIN_BRANCH to $UPSTREAM_BRANCH..."
  if ! git merge --ff-only "$UPSTREAM_BRANCH"; then
    echo >&2
    echo "error: $MAIN_BRANCH has local commits that upstream doesn't have, so it can't fast-forward." >&2
    echo "Put those changes on a feature branch and reset $MAIN_BRANCH before syncing again." >&2
    exit 1
  fi
  NEW_MAIN="$(git rev-parse --short "$MAIN_BRANCH")"

  echo
  echo "Synced $MAIN_BRANCH: $OLD_MAIN -> $NEW_MAIN"
  echo "Nothing was pushed. To publish the new main:"
  echo "  git push origin $MAIN_BRANCH"
  exit 0
fi

echo "Switching to $MAIN_BRANCH to update it..."
git switch "$MAIN_BRANCH"

if ! git merge --ff-only "$UPSTREAM_BRANCH"; then
  echo >&2
  echo "error: $MAIN_BRANCH has local commits that upstream doesn't have, so it can't fast-forward." >&2
  echo "Switching back to $CURRENT_BRANCH without changing anything." >&2
  git switch "$CURRENT_BRANCH"
  exit 1
fi

NEW_MAIN="$(git rev-parse --short "$MAIN_BRANCH")"

echo "Switching back to $CURRENT_BRANCH..."
git switch "$CURRENT_BRANCH"

echo "Rebasing $CURRENT_BRANCH onto $MAIN_BRANCH..."
if ! git rebase "$MAIN_BRANCH"; then
  echo >&2
  echo "error: the rebase stopped because of conflicts." >&2
  echo "Fix the conflicted files, then continue:" >&2
  echo "  git add <resolved-files>" >&2
  echo "  git rebase --continue" >&2
  echo "Or abandon the rebase and go back to how the branch was:" >&2
  echo "  git rebase --abort" >&2
  echo "Run ./scripts/sync-upstream.sh again once the branch is clean." >&2
  exit 1
fi

echo
echo "Synced $MAIN_BRANCH: $OLD_MAIN -> $NEW_MAIN"
echo "Rebased $CURRENT_BRANCH onto $MAIN_BRANCH."
echo "Nothing was pushed. To publish:"
echo "  git push origin $MAIN_BRANCH"
if git rev-parse --abbrev-ref --symbolic-full-name "@{upstream}" >/dev/null 2>&1; then
  echo "  git push --force-with-lease origin $CURRENT_BRANCH   # the branch was already pushed"
else
  echo "  git push -u origin $CURRENT_BRANCH   # first push of this branch"
fi
