#!/bin/sh
# Builds the documentation and puts it on the branch that GitHub Pages shows.
set -eu
cd "$(dirname "$0")/.."

(cd docs/site && npm ci && npm run build)
# The lists for dnf, if this computer has just made packages.
[ ! -d dist/rpm ] || cp -r dist/rpm docs/site/dist/
# Otherwise GitHub leaves out folders that start with an underscore.
touch docs/site/dist/.nojekyll

GIT_INDEX_FILE=$(mktemp -u)
export GIT_INDEX_FILE
trap 'rm -f "$GIT_INDEX_FILE"' EXIT
git_folder=$(git rev-parse --absolute-git-dir)
(cd docs/site/dist && git --git-dir="$git_folder" --work-tree=. add --all --force .)
tree=$(git write-tree)
from=$(git rev-parse --short HEAD)
if git fetch --quiet origin gh-pages 2>/dev/null; then
    commit=$(git commit-tree "$tree" -p FETCH_HEAD -m "The documentation of $from")
else
    commit=$(git commit-tree "$tree" -m "The documentation of $from")
fi
git push origin "$commit:refs/heads/gh-pages"
