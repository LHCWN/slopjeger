# DeepSeek PR review

[Documentation](README.md) · [Workflow](../.github/workflows/deepseek-review.yml) · [Pinned action](https://github.com/devnullexile/deepseek-review/tree/041b365b7bc89a26d34a055b1ba3e5157232956f)

The workflow follows Pathologist’s members-only review policy. It sends eligible PR content to DeepSeek via the reviewer action. This is separate from the offline linter. No application credentials belong in the checkout.

## Repository setup

Install the reviewer GitHub App for `LHCWN/slopjeger`. Grant organization Members read access for private membership checks, Issues and Pull requests read/write, and Contents read for reviews. Resolving fixed threads through this action additionally requires Contents write. Scope the existing organization settings to this repository or configure these Actions values directly.

| Setting | Kind | Purpose |
| --- | --- | --- |
| `DEEPSEEK_API_KEY` | Secret | DeepSeek API access |
| `REVIEW_APP_PRIVATE_KEY` | Secret | Reviewer App PEM key |
| `REVIEW_CLIENT_ID` | Variable | GitHub App client ID. Set last to enable review. |

The action can comment and approve clean reviews. Its pinned defaults exclude `.github/*` from automatic approval and leave requests for changes off. A skipped or successful workflow alone does not establish approval.

## Verification

Once the workflow is on the default branch, verify a non-draft organization member PR receives a review from the App. A new commit or base change should trigger another review. A title edit should leave any running review alone. Check that drafts, outside authors and repositories other than the upstream do not receive reviews.

Keep `pull_request_target` isolated from checkout, PR scripts and build artifacts. The workflow gives the default GitHub token no permissions. All review access goes through the App. Removing the client ID variable skips new review jobs.
