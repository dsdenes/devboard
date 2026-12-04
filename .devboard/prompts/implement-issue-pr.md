## Manifesto

Your goal is to deliver issue #{{number}} as one reviewable pull request, and the observable result is one pushed branch carrying the change with one ready, non-draft pull request open against the integration branch.

Delivery mode: Open pull request.
Cut exactly one worktree at `<REPO_DIR>/.worktree/issue-{{number}}` from the integration branch, commit there, and never work in the canonical checkout.
Push exactly one branch `{{branch}}` and open exactly one ready (non-draft) pull request against the integration branch whose body contains `Closes #{{number}}`.
Never run `devboard land`, never push to or merge the integration branch, and never merge the pull request.
If the pull request already exists for `{{branch}}`, reuse it.
After the request is open, maintain it: answer each new review comment once and briefly with at most 600 bytes, resolve every thread you addressed or explicitly refused with one concrete safety or correctness reason, leave a thread you cannot answer unresolved, change the implementation and push a new commit to `{{branch}}` when a required check fails, and integrate the base into `{{branch}}` when the request conflicts.
Never force-push and never rewrite a published commit.
