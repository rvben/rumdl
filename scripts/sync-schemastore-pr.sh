#!/usr/bin/env bash
set -euo pipefail

ROOT=$(pwd)
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT

TAG=$(cat schemastore-tag.txt)
BRANCH="rumdl-schema-update"

# Base the PR on upstream master. Only the schema branch is pushed to the fork.
git clone --depth=1 https://github.com/SchemaStore/schemastore.git "$WORK"
cd "$WORK"
git config user.name "github-actions[bot]"
git config user.email "github-actions[bot]@users.noreply.github.com"
git remote add fork https://github.com/rvben/schemastore.git
git checkout -B "${BRANCH}"

# Install dependencies first (Prettier needs prettier-plugin-sort-json)
npm ci

# Copy schema
cp "$ROOT/rumdl-schemastore.json" src/schemas/json/rumdl.json

# Format with Prettier to match SchemaStore's pre-commit hooks
npx prettier --write src/schemas/json/rumdl.json

# Check for actual changes vs master
if git diff --quiet HEAD -- src/schemas/json/rumdl.json; then
  echo "✅ Schema matches master, nothing to do"
  exit 0
fi

# Validate schema
echo "Running SchemaStore validation..."
if ! node cli.js check --schema-name=rumdl.json; then
  echo "❌ Schema validation failed"
  exit 1
fi
echo "✅ Schema validation passed"

# Generate changelog
CHANGELOG=$(python3 "$ROOT/scripts/schemastore_pr.py" changes "$ROOT/schemastore-current.json" src/schemas/json/rumdl.json)

# Commit and push
git add src/schemas/json/rumdl.json
git commit -m "feat(rumdl): update schema to ${TAG}"
git -c 'credential.https://github.com.helper=' -c 'credential.https://github.com.helper=!gh auth git-credential' push fork "${BRANCH}" --force

python3 "$ROOT/scripts/schemastore_pr.py" "$TAG" "$BRANCH" "$CHANGELOG"
