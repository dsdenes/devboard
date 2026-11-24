#!/usr/bin/env bash
# devboard-collect-pr-knowledge.sh
# Collect human-authored comments from the most recent pull requests of a repository.
#
# Usage:
#   devboard-collect-pr-knowledge.sh [count|all] [owner/repo] [output-dir]
#
#   count       Number of most recently created pull requests to collect (default: 100).
#   all         Collect every pull request in the repository.
#   owner/repo  Repository to read. Defaults to the GitHub remote of the current checkout.
#   output-dir  Directory for the raw collection.
#               Defaults to .devboard/.tmp/pr-comment-knowledge/raw, inside the host.
#
# Environment:
#   GH_TOKEN      Token to use. When unset or unauthorized, the script tries every
#                 `gh` account and uses the first one that can read the repository.
#   FORCE         Set to 1 to refetch pull requests that already have a PR file.
#
# Output:
#   prs.jsonl           Selected pull requests, newest first.
#   index.jsonl         One record per collected pull request with comment counts.
#   comments.jsonl      Every collected comment as one JSON object per line.
#   comments/pr-*.jsonl Per-PR normalized comments (source for comments.jsonl).
#   pr-<number>.md      Human-readable comment bundle for one pull request.
#   manifest.json       Repository, selection, and collection metadata.
#
# The script only reads human-authored _comments_ (issue comments, inline review
# comments, review summaries). Bot accounts and automated review agents are always
# excluded. It does not fetch pull request descriptions, diffs, commits, or code.

set -euo pipefail

usage() {
  cat <<'EOF'
Usage: devboard-collect-pr-knowledge.sh [count|all] [owner/repo] [output-dir]

  count       Most recently created pull requests to collect (default: 100)
  all         Collect every pull request in the repository
  owner/repo  Repository to read (default: GitHub remote of this checkout)
  output-dir  Output directory
              (default: .devboard/.tmp/pr-comment-knowledge/raw, inside the host)

Environment:
  GH_TOKEN      Token override; otherwise the first gh account with access is used
  FORCE         Set to 1 to refetch pull requests already present in output-dir
EOF
}

die() {
  printf '[ERROR] %s\n' "$*" >&2
  exit 1
}

if [[ "${1:-}" == "-h" || "${1:-}" == "--help" ]]; then
  usage
  exit 0
fi

COUNT_ARG="${1:-100}"
REPO_ARG="${2:-}"
OUT_DIR="${3:-.devboard/.tmp/pr-comment-knowledge/raw}"

if [[ "$COUNT_ARG" != "all" && ! "$COUNT_ARG" =~ ^[1-9][0-9]*$ ]]; then
  die "count must be a positive integer or 'all' (got: $COUNT_ARG)"
fi

command -v gh >/dev/null 2>&1 || die "gh CLI not found"
command -v jq >/dev/null 2>&1 || die "jq not found"

# ---------------------------------------------------------------------------
# Repository resolution
# ---------------------------------------------------------------------------

repo_from_git() {
  local url
  url=$(git remote get-url origin 2>/dev/null) || return 1
  url="${url%.git}"
  case "$url" in
    https://github.com/*) printf '%s\n' "${url#https://github.com/}" ;;
    git@github.com:*) printf '%s\n' "${url#git@github.com:}" ;;
    ssh://git@github.com/*) printf '%s\n' "${url#ssh://git@github.com/}" ;;
    *) return 1 ;;
  esac
}

if [[ -n "$REPO_ARG" ]]; then
  REPO="$REPO_ARG"
else
  REPO=$(repo_from_git) || die "cannot infer owner/repo from the origin remote; pass it explicitly"
fi
[[ "$REPO" =~ ^[^/]+/[^/]+$ ]] || die "repository must be owner/repo (got: $REPO)"

# ---------------------------------------------------------------------------
# Authorized account resolution
# ---------------------------------------------------------------------------

can_read_repo() {
  GH_TOKEN="$1" gh api "repos/$REPO" --jq .full_name >/dev/null 2>&1
}

if [[ -n "${GH_TOKEN:-}" ]] && can_read_repo "$GH_TOKEN"; then
  :
else
  ACCOUNT=""
  while IFS= read -r login; do
    [[ -n "$login" ]] || continue
    token=$(gh auth token --user "$login" 2>/dev/null) || continue
    if can_read_repo "$token"; then
      ACCOUNT="$login"
      export GH_TOKEN="$token"
      break
    fi
  done < <(gh auth status --json hosts --jq '.hosts["github.com"][]?.login' 2>/dev/null)
  [[ -n "$ACCOUNT" ]] || die "no authenticated gh account can read $REPO; run 'gh auth login'"
  printf '[INFO] Reading %s with gh account %s\n' "$REPO" "$ACCOUNT" >&2
fi

# ---------------------------------------------------------------------------
# Pull request selection
# ---------------------------------------------------------------------------

mkdir -p "$OUT_DIR" "$OUT_DIR/comments"
PRS_FILE="$OUT_DIR/prs.jsonl"
INDEX_FILE="$OUT_DIR/index.jsonl"
COMMENTS_FILE="$OUT_DIR/comments.jsonl"
COMMENTS_DIR="$OUT_DIR/comments"
MANIFEST_FILE="$OUT_DIR/manifest.json"

TMP_DIR=$(mktemp -d "$OUT_DIR/.collect.XXXXXX")
trap 'rm -rf "$TMP_DIR"' EXIT

: > "$TMP_DIR/prs.jsonl"

PAGE=1
while :; do
  page_json=$(gh api "repos/$REPO/pulls?state=all&per_page=100&page=$PAGE&sort=created&direction=desc") \
    || die "failed to list pull requests (page $PAGE)"
  page_count=$(jq 'length' <<<"$page_json")
  jq -c '.[] | {number, title, state, url: .html_url, createdAt: .created_at,
                mergedAt: .merged_at, author: .user.login, isDraft}' <<<"$page_json" \
    >> "$TMP_DIR/prs.jsonl"
  if [[ "$page_count" -lt 100 ]]; then
    break
  fi
  if [[ "$COUNT_ARG" != "all" && $(wc -l < "$TMP_DIR/prs.jsonl") -ge "$COUNT_ARG" ]]; then
    break
  fi
  PAGE=$((PAGE + 1))
done

if [[ "$COUNT_ARG" != "all" ]]; then
  head -n "$COUNT_ARG" "$TMP_DIR/prs.jsonl" > "$PRS_FILE"
else
  cp "$TMP_DIR/prs.jsonl" "$PRS_FILE"
fi

SELECTED=$(wc -l < "$PRS_FILE" | tr -d ' ')
[[ "$SELECTED" -gt 0 ]] || die "no pull requests found in $REPO"
printf '[INFO] Selected %s pull request(s) from %s\n' "$SELECTED" "$REPO" >&2

# ---------------------------------------------------------------------------
# Comment collection
# ---------------------------------------------------------------------------

# Automatic review agents and service accounts. Some report themselves as User,
# so the login denylist is required in addition to the Bot type check.
AUTOMATION_LOGIN_RE='^(copilot|coderabbit|code-rabbit|qodo|greptile|sourcery|sonar|sonarqube|codeium|cursor|devin|gemini|claude|openai|chatgpt|codex|amazon-q|aws-q|srv-github-snyk|snyk|dependabot|renovate|release-please|github-actions|srv-|mergify|semantic-release|imgbot|allcontributors|pre-commit-ci|pyup|whitesource|mend|fossabot|license-cla|cla-assistant|welcome)'

HUMAN_FILTER='select((.user.type // "User") != "Bot")
  | select((.user.login // "") | ascii_downcase | test("'"$AUTOMATION_LOGIN_RE"'") | not)'

fetch_pr_comments() {
  local number="$1"
  local issue_jsonl="$TMP_DIR/issue-$number.jsonl"
  local review_jsonl="$TMP_DIR/review-$number.jsonl"
  local summary_jsonl="$TMP_DIR/summary-$number.jsonl"

  : > "$issue_jsonl"
  : > "$review_jsonl"
  : > "$summary_jsonl"

  gh api --paginate "repos/$REPO/issues/$number/comments?per_page=100" \
    --jq ".[] | $HUMAN_FILTER
      | select(.body != null and (.body | gsub(\"\\\\s\"; \"\") | length > 0))
      | {kind: \"issue\", id, user: .user.login, createdAt: .created_at, body,
         url: .html_url, path: null, line: null, inReplyTo: null}" > "$issue_jsonl" \
    || return 1

  gh api --paginate "repos/$REPO/pulls/$number/comments?per_page=100" \
    --jq ".[] | $HUMAN_FILTER
      | select(.body != null and (.body | gsub(\"\\\\s\"; \"\") | length > 0))
      | {kind: \"review\", id, user: .user.login, createdAt: .created_at, body,
         url: .html_url, path, line: (.line // .original_line),
         inReplyTo: .in_reply_to_id}" > "$review_jsonl" \
    || return 1

  gh api --paginate "repos/$REPO/pulls/$number/reviews?per_page=100" \
    --jq ".[] | $HUMAN_FILTER
      | select(.body != null and (.body | gsub(\"\\\\s\"; \"\") | length > 0))
      | {kind: \"summary\", id, user: .user.login, createdAt: .submitted_at, body,
         url: .html_url, path: null, line: null, inReplyTo: null, state}" > "$summary_jsonl" \
    || return 1

  return 0
}

write_pr_markdown() {
  local number="$1" title="$2" url="$3" state="$4" author="$5"
  local created="$6" merged="$7" issue_count="$8" review_count="$9" summary_count="${10}"
  local out="$OUT_DIR/pr-$number.md"

  {
    printf '# PR #%s — %s\n\n' "$number" "$title"
    printf -- '- URL: %s\n' "$url"
    printf -- '- State: %s\n' "$state"
    printf -- '- Author: @%s\n' "$author"
    printf -- '- Created: %s\n' "$created"
    if [[ -n "$merged" && "$merged" != "null" ]]; then
      printf -- '- Merged: %s\n' "$merged"
    fi
    printf -- '- Human comments: %s issue, %s inline review, %s review summar%s\n' \
      "$issue_count" "$review_count" "$summary_count" \
      "$([[ "$summary_count" == "1" ]] && echo y || echo ies)"

    if [[ $((issue_count + review_count + summary_count)) -eq 0 ]]; then
      printf '\n_No human-authored comments._\n'
      return 0
    fi

    for spec in "issue:Issue comments:$TMP_DIR/issue-$number.jsonl" \
                "review:Inline review comments:$TMP_DIR/review-$number.jsonl" \
                "summary:Review summaries:$TMP_DIR/summary-$number.jsonl"; do
      rest="${spec#*:}"; heading="${rest%%:*}"; file="${rest#*:}"
      [[ -s "$file" ]] || continue
      printf '\n## %s\n' "$heading"
      jq -r '
        "\n### @" + .user + " — " + (.createdAt // "")
        + (if .path then " — `" + .path + "`" + (if .line then ":" + (.line|tostring) else "" end) else "" end)
        + "\nSource: " + (.url // "")
        + (if .inReplyTo then "\nReply to comment id: " + (.inReplyTo|tostring) else "" end)
        + (if .state then "\nReview state: " + .state else "" end)
        + "\n\n" + .body + "\n"' "$file"
    done
  } > "$out"
}

: > "$TMP_DIR/index.jsonl"
DONE=0

while IFS= read -r pr; do
  number=$(jq -r '.number' <<<"$pr")
  title=$(jq -r '.title' <<<"$pr")
  url=$(jq -r '.url' <<<"$pr")
  state=$(jq -r '.state' <<<"$pr")
  author=$(jq -r '.author' <<<"$pr")
  created=$(jq -r '.createdAt' <<<"$pr")
  merged=$(jq -r '.mergedAt // ""' <<<"$pr")

  DONE=$((DONE + 1))

  if [[ "${FORCE:-0}" != "1" && -s "$OUT_DIR/pr-$number.md" ]]; then
    printf '[%s/%s] #%s cached\n' "$DONE" "$SELECTED" "$number" >&2
    continue
  fi

  fetch_pr_comments "$number" || die "failed to collect comments for PR #$number"
  issue_file="$TMP_DIR/issue-$number.jsonl"
  review_file="$TMP_DIR/review-$number.jsonl"
  summary_file="$TMP_DIR/summary-$number.jsonl"

  issue_count=$(wc -l < "$issue_file" | tr -d ' ')
  review_count=$(wc -l < "$review_file" | tr -d ' ')
  summary_count=$(wc -l < "$summary_file" | tr -d ' ')

  write_pr_markdown "$number" "$title" "$url" "$state" "$author" \
    "$created" "$merged" "$issue_count" "$review_count" "$summary_count"

  if [[ -s "$issue_file" || -s "$review_file" || -s "$summary_file" ]]; then
    jq -c --argjson pr "$number" --arg title "$title" --arg prUrl "$url" \
      '. + {pr: $pr, prTitle: $title, prUrl: $prUrl}' \
      "$issue_file" "$review_file" "$summary_file" > "$COMMENTS_DIR/pr-$number.jsonl"
  else
    : > "$COMMENTS_DIR/pr-$number.jsonl"
  fi

  jq -nc --argjson number "$number" --arg title "$title" --arg url "$url" \
    --arg state "$state" --arg author "$author" --arg createdAt "$created" \
    --arg mergedAt "$merged" --argjson issue "$issue_count" \
    --argjson review "$review_count" --argjson summary "$summary_count" \
    '{number: $number, title: $title, url: $url, state: $state, author: $author,
      createdAt: $createdAt, mergedAt: $mergedAt,
      comments: {issue: $issue, review: $review, summary: $summary,
                 total: ($issue + $review + $summary)}}' >> "$TMP_DIR/index.jsonl"

  printf '[%s/%s] #%s(%s) %s issue, %s review, %s summary\n' \
    "$DONE" "$SELECTED" "$number" "$state" "$issue_count" "$review_count" "$summary_count" >&2
done < "$PRS_FILE"

# Merge with cached records so repeated runs keep previously collected PRs.
if [[ -s "$INDEX_FILE" ]]; then
  jq -sc 'group_by(.number) | map(.[-1]) | sort_by(-.number)[]' \
    "$INDEX_FILE" "$TMP_DIR/index.jsonl" > "$TMP_DIR/index-merged.jsonl"
else
  jq -sc 'sort_by(-.number)[]' "$TMP_DIR/index.jsonl" > "$TMP_DIR/index-merged.jsonl"
fi
mv "$TMP_DIR/index-merged.jsonl" "$INDEX_FILE"

if compgen -G "$COMMENTS_DIR/pr-*.jsonl" >/dev/null; then
  cat "$COMMENTS_DIR"/pr-*.jsonl | jq -c 'select(.id != null)' | sort -u > "$COMMENTS_FILE"
else
  : > "$COMMENTS_FILE"
fi

jq -n --arg repo "$REPO" --arg count "$COUNT_ARG" --argjson selected "$SELECTED" \
  --arg generatedAt "$(date -u +%Y-%m-%dT%H:%M:%SZ)" \
  '{repository: $repo, requested: $count, selected: $selected,
    authors: "human only", generatedAt: $generatedAt}' > "$MANIFEST_FILE"

printf '[INFO] Wrote %s PR file(s), %s comment(s) to %s\n' \
  "$SELECTED" "$(wc -l < "$COMMENTS_FILE" | tr -d ' ')" "$OUT_DIR" >&2
