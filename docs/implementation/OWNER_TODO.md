# What only the owner can do

These steps need your GitHub or crates.io account. Everything else is tracked in the [ledger](ledger.md). Do them in order.

Commands run in the `migrater` folder unless a step says otherwise.

## Already done

| Step | How it was checked on 2026-12-25 |
|---|---|
| Create the GitHub repository | <https://github.com/ctrl-routing-Mosesgarlic/migrater> opens without signing in |
| Add the remote | `git remote -v` shows `origin` pointing at it |
| Push the first version | `main` on GitHub is at commit `9e3deac` |
| Put the repository URL in `Cargo.toml` | `repository = "https://github.com/ctrl-routing-Mosesgarlic/migrater"` is under `[workspace.package]`, and all seven published crates use it |

## 1. Push the new work

**Why:** the newest commits are only on this computer, on the branch `implementation`. They fix the CI jobs that failed on `9e3deac`, and GitHub cannot test them until they are pushed.

**Do:**

```sh
git push -u origin implementation
```

**Check:** the command ends with `branch 'implementation' set up to track 'origin/implementation'`, and the branch appears in the branch list on GitHub.

**Closes:** nothing yet. Step 2 needs it.

## 2. Read the CI result

**Why:** some rows need proof from macOS, Windows, or servers that GitHub starts. A run on this computer does not count for them.

**Do:**

1. Open <https://github.com/ctrl-routing-Mosesgarlic/migrater/actions?query=branch%3Aimplementation>.
2. Wait until no run has a yellow dot. The first run can take a while, because nothing is cached.
3. Each run should have a green tick:

| Workflow | What it proves | Rows |
|---|---|---|
| `platforms` | the same checksum on Linux, macOS and Windows | 09 |
| `services`, the five `postgres` jobs | PostgreSQL 15 to 19 | 19 |
| `services`, the two `mysql` jobs | MySQL 8.4 and 9 | 20 |
| `services`, the two `mongodb` jobs | MongoDB replica set and standalone | 21 |
| `ci`, `msrv` and all of the above | the whole matrix | 31 |

`release` shows as skipped. That is right until step 7.

**If one is red:** open it, open the job with the red cross, and copy the last 50 lines of the failed step into a message to me. Do not re-run it first.

**Check:** all four workflows are green for the same commit. Tell me the commit, and I will record it in the ledger.

**Closes:** 09, 19, 20, 21 and 31.

## 3. Put the work on `main`

**Why:** releases are made from `main`.

**Do**, once step 2 is green:

```sh
git switch main
git merge --ff-only implementation
git push origin main
```

**Check:** `git log -1 --oneline origin/main` shows the commit from step 2.

**Closes:** nothing by itself.

## 4. Make a crates.io account and token

**Why:** the first version of each crate has to be published by hand. Trusted publishing (step 6) only works for crates that already exist.

**Do:**

1. Open <https://crates.io> and choose **Log in with GitHub**.
2. Open <https://crates.io/settings/profile>, enter an email address, and click the link crates.io sends you. Publishing is refused without a verified address.
3. Open <https://crates.io/settings/tokens> and choose **New Token**. Name it `migrater first release`, let it expire after 7 days, and tick only the scope `publish-new`.
4. Copy the token, then run this and paste it when asked:

```sh
cargo login
```

Never put the token in a file in this repository, or in a chat.

**Check:** `cargo login` says the token was saved.

**Closes:** nothing by itself.

## 5. Publish the seven crates once

**Why:** this puts Migrater on crates.io. **It cannot be undone.** A version can be yanked, but never deleted or replaced.

All seven names were free on 2026-12-25. Rehearse first; this uploads nothing:

```sh
git switch main
git status --short
cargo publish --workspace --dry-run --locked
```

`git status` should list nothing except `real_test/`, your own test folder.

Then publish in this order, because each crate needs the ones above it:

```sh
cargo publish --locked -p migrater-schema
cargo publish --locked -p migrater-macros
cargo publish --locked -p migrater-core
cargo publish --locked -p migrater-sql
cargo publish --locked -p migrater-nosql
cargo publish --locked -p migrater
cargo publish --locked -p migrater-cli
```

crates.io accepts five new crates in a row, then one every 10 minutes. The sixth or seventh command may therefore fail with `429 Too Many Requests`. Nothing is broken: wait 10 minutes and run that same command again.

**Check**, in a folder outside this project:

```sh
cargo install migrater-cli --locked
cargo db --version
```

It prints `0.1.0`. `~/.cargo/bin` holds one new program, `cargo-db`.

**Closes:** part of 32.

## 6. Turn on trusted publishing

**Why:** later releases then need no stored token. GitHub proves to crates.io who it is and gets a token that lasts 30 minutes.

**Do**, once for each of the seven crates:

1. Open `https://crates.io/crates/<name>/settings`, for example <https://crates.io/crates/migrater/settings>.
2. Under **Trusted Publishing**, choose **Add**, then **GitHub**.
3. Fill in:
   - Repository owner: `ctrl-routing-Mosesgarlic`
   - Repository name: `migrater`
   - Workflow filename: `release.yml`
   - Environment: leave empty
4. Save.

Then delete the token from step 4 at <https://crates.io/settings/tokens> and run `cargo logout`.

**Check:** each of the seven settings pages lists the repository and `release.yml`.

**Closes:** part of 32.

## 7. Switch the release workflow on

**Why:** `release.yml` is off on purpose. Before step 6 it could only fail, as it did on `9e3deac`.

**Do:**

1. Open <https://github.com/ctrl-routing-Mosesgarlic/migrater/settings/variables/actions>, choose **New repository variable**, name it `CRATES_IO_READY`, and give it the value `true`.
2. Open <https://github.com/ctrl-routing-Mosesgarlic/migrater/settings/actions>. Under **Workflow permissions**, tick **Allow GitHub Actions to create and approve pull requests**, then **Save**.

After the next push to `main` with a change to a crate, the workflow opens a pull request with the new version and changelog. Merging it publishes that version.

**Check:** the `release` run for that push is green, and the pull request is there.

**Closes:** 32, together with steps 5 and 6. Tell me when it is green, and I will record it.
