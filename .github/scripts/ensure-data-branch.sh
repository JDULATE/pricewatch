#!/usr/bin/env bash
# Creates the orphan `data` branch (with an example productos.toml) if it does
# not exist yet. Run from the root of a checkout of the main branch.
set -euo pipefail

remote="${1:-origin}"

if git ls-remote --exit-code --heads "$remote" data >/dev/null 2>&1; then
  echo "La rama data ya existe."
  exit 0
fi

git config user.name "github-actions[bot]"
git config user.email "41898282+github-actions[bot]@users.noreply.github.com"

seed="$(mktemp -d)/seed"
git worktree add --orphan -b data "$seed"
cp productos.example.toml "$seed/productos.toml"
git -C "$seed" add productos.toml
git -C "$seed" commit -q -m "chore(data): create data branch"
git -C "$seed" push "$remote" data
echo "::notice::Se creó la rama data con un productos.toml de ejemplo."
