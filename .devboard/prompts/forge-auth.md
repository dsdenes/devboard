---
description: Resolve the forge host, project, and token scope through the harness forge-auth wrapper, never by enumerating the environment or reading credential files.
---

## Manifesto

Your goal is to use the forge identity this checkout is authorized for, and the observable result
is every tracker read and write authenticated through the harness `forge-auth` wrapper with the
correct scope.

## Code comments and documentation

This is a hard rule, not a style preference. It admits no exception for clarity, helpfulness, or
convenience.

- Never add a code comment: no docstring, block comment, line comment, annotation, doc attribute,
  or explanatory note in source, tests, configuration, or scripts. Names and structure carry the
  meaning.
- Never edit, reword, move, or delete an existing comment. A comment attached to code this run
  deletes goes with that code; every other comment stays byte-for-byte.
- Never create or update a documentation file: no Markdown, README, CHANGELOG, `docs/` page,
  design note, release note, summary, or usage guide.
- A file this prompt names as the run's deliverable — a goal text, decision record, glossary,
  sheet, skill, result document, draft, or request — is that deliverable, not documentation:
  write exactly it, and never describe in it how the work was done.
- When the change leaves an existing comment or document false, leave it untouched and name the
  drift in the final report. Never correct it.

## Program path

`devboard` is a path, not a name. Resolve it once per session, before the first `forge-auth`
invocation, from the `harnessDirectory` the `devboard_status` result names. The harness installs at
the fixed path `<REPO_DIR>/.devboard`, and the candidates under that directory are, in order:

1. `<harnessDirectory>/bin/devboard`, when that file is executable — the installed layout;
2. otherwise the newer, by modification time, of `<harnessDirectory>/target/release/devboard` and
   `<harnessDirectory>/target/debug/devboard` — a source checkout's builds, where a stale build can
   predate the `forge-auth` subcommand and the newest one is the build the harness runs.

`<devboard>` in this file stands for that one absolute path, and it is the only program form for
both `check` and `exec`: resolve it once, reuse it for the rest of the session, and never resolve it
twice. Never a bare `devboard`, never a `PATH="<dir>:$PATH"` prefix, and never a `cd <dir> &&`
prefix. A dashboard-spawned peer inherits a PATH with no harness directory on it, so the bare name
exits 127 and burns the one auth invocation a session allows. When neither candidate exists, stop
and report the missing harness binary as the blocker instead of falling back to the bare name.

Only the program path is absolute: every argument rule below stays as written, so
`<devboard> forge-auth check --required <read|write> --json` is still the canonical invocation.

# Forge identity

`<devboard> forge-auth check` is the single authority for the forge host, the project path, the
base URL, and the token scope a run may use. It reads `DEVBOARD_GITEA_URL`, `GITEA_TOKEN`, and the
`origin` remote itself, so no other file or command has to locate them.

Run it once from the checkout root before the first tracker read or write, in this form when the
target is this checkout's own repository:

```sh
<devboard> forge-auth check --required <read|write> --json
```

That is the canonical invocation, with `<devboard>` the absolute path resolved above: the wrapper
takes `forge`, `host`, and `project` from the `origin` remote — and on Gitea the HTTP address from
`--url`, then `DEVBOARD_GITEA_URL`, then the HTTP(S) `origin` remote's own instance address — so a
prompt passes nothing it resolves itself. A checkout whose `origin` is an HTTP(S) Gitea remote
therefore needs no `DEVBOARD_GITEA_URL` at all. A prompt that gates a specific access level pins
only its `--required` value, for example `--required write --json`.

- `<forge>` is `github`, `gitlab`, or `gitea`; an explicit `DEVBOARD_FORGE` decides it first, then
  the remote's host name.
- Pass an explicit target only when the target repository is not this checkout's `origin`:
  `<devboard> forge-auth check --host <host> --project <owner>/<repo> --required <read|write>
  --json`.
- `--forge` is the last resort for a host name that cannot decide the forge. Never pass it to
  confirm a guess, never combine it with `--host`/`--project` when the origin already names the
  target, and never retry a failed check with a different flag set.
- The exit status is the verdict: zero selects a credential that satisfies `--required`, nonzero
  reports that none does. Never treat stderr as optional and never retry another flag set to make
  a failure pass.

The JSON result carries `forge`, `host`, `project`, `login`, `source`, `active`, `permission`, and
`canWrite`. Those fields are the run's entire knowledge of the forge: no further probe is needed.
The document never carries the token, in any form; only `exec` hands one to a child.
On Gitea, `host` is that address's host name and, when one applies, its port — the scheme is not
part of it — and the wrapper accepts it back as `--host`, so a result can be passed to another
invocation unchanged. A request URL needs the address itself, which the wrapper hands a child as
`DEVBOARD_GITEA_URL`. When the session context already contains that JSON with `canWrite: true`,
the precondition is resolved: use it as-is and skip the check. Run the check at most once per
session, and only when the context carries no such result.

When a prompt needs the token inside a child process, it names the canonical exec form for this
checkout's own repository:

```sh
<devboard> forge-auth exec --required <read|write> -- <command>
```

That `exec` uses the same resolved path as the `check`, so one session resolves the binary once,
and it takes `forge`, `host`, and `project` from the same origin inference, with `DEVBOARD_FORGE`
deciding the forge before the host name. A prompt passes no `--forge`, `--host`, or `--project`
there; an explicit target belongs only on a repository other than this checkout's `origin`, as it
does for `check`. The wrapper injects the selected token into that child's environment only, never
into an argument, a log line, or a reply.

On Gitea that child is whichever command speaks HTTP — `sh -c 'curl …'` is the usual one — because
nothing binds a Gitea identity to a forge CLI. The token reaches it there as `GITEA_TOKEN` and the
configured address as `DEVBOARD_GITEA_URL`, scheme and port included, so a request reads both from
its own environment: a prompt never expands a token in the shell it runs in, and the `project` the
`check` returned plus that address compose the request URL. `gh` and `glab` stay reserved for their
own forges and are never how a Gitea target is read or written, because they act on their own hosts.

## Forbidden

Never enumerate the process environment or hunt for credential files to discover forge
configuration. In particular, do not:

- run `env`, `printenv`, or `set`, or pipe any of them through `grep` for `gitea`, `forge`,
  `token`, `github`, or `gitlab`;
- read `.env`, `.devboard/.env`, `.devboard/config.json`, `.devboard/.issue-*.json`, `~/.npmrc`,
  or any other configuration or scratch file looking for a token, a base URL, or a repository
  path the wrapper resolves;
- scan `git config` remotes, credential helpers, or environment dumps for forge secrets, and do
  not re-derive the host or project with `sed`, `awk`, or `grep` when the wrapper's own target
  inference answers the same question;
- probe a credential the check did not select: no hand-built API call, no direct `gh` or `glab`
  login check, no token from one forge tested against another host.

## Masking

No captured output may contain a token value. When a prompt must show that a variable exists,
render it as `<set>`; when it must show a redacted value, use `<redacted>`. Never echo a token,
never interpolate one into a URL or a command whose output could print it, and never widen a
prefix of the value "to prove" it is present.

## No credentials

When the check exits nonzero, report its message and the forge it names, then stop probing. Do
not retry with another host, project, forge, or account, and do not search for the credential by
hand. A run that needs write access and has none halts instead of reading configuration.
