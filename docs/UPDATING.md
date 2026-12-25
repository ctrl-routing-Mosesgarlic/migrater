# How to update Migrater

Follow these steps for every change, whether you are the owner, a contributor or an AI model. They are the same for a one-line fix and a new feature.

This page is the order of work. The rules behind it live in the [build rules](migrater-build-rules.md), and the state of the project in the [ledger](implementation/ledger.md). If this page and a rule disagree, the rule wins.

## What needs the owner's yes

- Publishing to crates.io, every time. It cannot be undone.
- Creating or pushing a version tag, and its exact number.
- Force-pushing, or deleting a branch or tag. The normal steps never need any of these.
- Typing a passphrase, password or token. The owner types it in their own terminal, never in a chat or a file.

An AI model asks and waits at these points. An earlier yes does not cover the next time.

## 1. Start clean

```sh
git fetch origin
git status -sb
git switch implementation
git merge --ff-only origin/main
```

Work on `implementation`. Files you did not make stay out of your commits: name the paths you commit, and do not use `git add -A`. `real_test/` is the owner's own folder and is never committed.

## 2. Write the failing test first

1. Write a test that shows the problem, run it, and see it fail for the reason you expect.
2. Make the change.
3. See the same test pass.

Anything that touches a database needs a test on real servers, on every backend it can affect. Put it in `crates/migrater-testkit/tests/services.rs`, where one case runs on all of them. Connect as an ordinary account, never as an administrator: `root` hid MySQL error 1419 from every test until 2026-12-25.

## 3. Write it down

| What changed | Where to write it |
|---|---|
| Something a user can notice | `CHANGELOG.md`, under `[Unreleased]`, and the page in `docs/user/` |
| Work on a checklist item, or a problem found | `docs/implementation/ledger.md` |
| A decision that departs from the guide or changes a rule | a new file in `docs/adr/` |
| A step only the owner can do | `docs/implementation/OWNER_TODO.md` |

Never mark a ledger row `done` before its proof exists. If a rule asks for CI, write "passed locally, waiting for CI" until CI is green.

## 4. Commit, then run the gate on a clean copy

Commit first, because the gate must test what you will push and nothing else:

```sh
git commit -m "Say what changed" -- path/one path/two
```

Then run the whole gate, also when only documents changed. The servers must be running (`cargo xtask services up`, see [CONTRIBUTING](../CONTRIBUTING.md)), and at least 10 GB must be free.

```sh
rm -rf target/clean-check
git clone -q . target/clean-check
source target/services/env
cd target/clean-check
export CI=true CARGO_PROFILE_DEV_DEBUG=0
unset CARGO_TARGET_DIR
cargo fmt --all -- --check &&
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings &&
cargo nextest run --workspace --all-features --locked --no-fail-fast &&
cargo test --workspace --doc --all-features --locked &&
cargo hack check --workspace --feature-powerset --depth 2 --all-targets --locked &&
cargo deny check &&
cargo run --locked -p xtask -- forbid boundaries ledger contracts &&
echo "GATE PASSED"
cd ../..
```

Go on only when the last line says `GATE PASSED`. The clean copy must use its own build folder. A borrowed one once checked an old copy of the ledger and passed wrongly.

A failure is real until you have evidence that it is not. Read the server's own log or repeat the test many times before you call it a slow disk or bad luck.

## 5. Push

```sh
git fetch origin
git merge-base --is-ancestor origin/main implementation && echo "safe to push"
git push origin implementation:main implementation
git fetch . implementation:main
```

If `safe to push` does not appear, `main` has moved. Merge `origin/main` into `implementation`, run the gate again, and then push. Never use `--force`.

If git asks for a passphrase that you cannot type where you are, the owner loads the key once in their own terminal with `ssh-add`.

## 6. Read CI

Open <https://github.com/ctrl-routing-Mosesgarlic/migrater/actions> and find your commit. These must be green:

| Workflow | Jobs |
|---|---|
| `ci` | the gate |
| `msrv` | the oldest supported Rust |
| `services` | PostgreSQL 15 to 19, MySQL 8.4 and 9, MongoDB replica set and standalone |
| `platforms` | Linux, macOS and Windows |

`release` says "skipped" until the owner switches it on.

### When a job is red

Open the job and find the step that failed. The log is only shown to people who are signed in to GitHub.

| What you see | What it means | What to do |
|---|---|---|
| A step has a red cross | Our code, test or workflow failed | Reproduce it locally, fix it with a test, and start again at step 2 |
| `The job was not acquired by Runner of type hosted even after multiple attempts`, or `Internal server error`, and no step ran | GitHub had no machine. None of our code ran | Choose **Re-run failed jobs** on the run's page, or let the next push run it again |
| `Due to capacity constraints, jobs targeting macOS arm64 runners may experience longer queue times` | GitHub is short of macOS machines | Wait. It is a notice, not a failure |

A job that never ran is not green. Do not close a row, tag or publish on it, even when the same job passed on an earlier commit.

When everything is green, add the commit and the links of the runs to the ledger rows they prove. That is a new commit, so it goes through steps 4 to 6 as well.

## 7. Try it by hand

Do this before every release, and after any change to what `cargo db` does to a database. Use a small project like the owner's `real_test/shop-api-sample/shop-api`, with an empty database, on MySQL **and** PostgreSQL:

1. `migrate:status`, then `migrate`
2. `make:migration add_phone_to_users --format rust`, fill it in, `migrate:status`, `migrate`
3. `migrate:rollback --steps 1 --confirm`, then `migrate` again
4. `migrate:fresh --confirm`
5. Start the app and open `/health`

After every command, look at the real tables with the database's own client, not with `cargo db`. Compare **column types, defaults, unique keys and foreign keys**, not only names. On 2026-12-25 this found a missing foreign key on MySQL that every automatic test had missed.

## 8. Release a new version

Only after steps 1 to 7, with every job green, and with the owner's yes to the exact number.

1. **Choose the number.** Before 1.0: `0.1.0` to `0.1.1` for fixes, and to `0.2.0` for anything that can break a user's project. A change to migration checksums, history tables, exit codes or file formats always counts as breaking.
2. **Change it everywhere at once.** In the root `Cargo.toml`, change `version` under `[workspace.package]` and in the six `migrater-…` and `migrater` lines under `[workspace.dependencies]`. Then run `cargo check --workspace` to update `Cargo.lock`.
3. **Update the changelog.** Move the lines under `[Unreleased]` to a new heading, such as `## [0.1.1] - 2027-01-15`.
4. **Do steps 4 to 6 again** on that commit.
5. **Tag it**, once every job on that exact commit is green:

   ```sh
   git tag -a v0.1.1 -m "Migrater 0.1.1" <commit>
   git push origin v0.1.1
   ```

   The tag, the crate versions and the changelog must say the same number. A tag starts no release, because `release.yml` runs only on pushes to `main`. Check that this is still true first. Never move a tag that has been pushed; make a new version instead.
6. **Rehearse the publish** from the tagged commit. This uploads nothing:

   ```sh
   cargo publish --workspace --dry-run --locked
   ```

7. **Ask the owner**, showing the exact commands. After the yes, follow [the owner's list](implementation/OWNER_TODO.md).

A published version can never be replaced. If it has a mistake, release a new version, and yank the bad one if it is harmful.

## Before you say it is finished

- The gate passed on a clean copy of the exact commit you pushed.
- Every CI job on that commit is green, not only most of them.
- The ledger says what happened, including what failed and what was not tested.
- Your report says which of these you checked, and which you did not.
