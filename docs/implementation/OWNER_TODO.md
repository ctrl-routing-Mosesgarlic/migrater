# What only the owner can do

These steps need your GitHub or crates.io account. Everything else is tracked in the [ledger](ledger.md). Do them in order.

Commands run in the `migrater` folder unless a step says otherwise.

## Already done

| Step | How it was checked on 2026-12-25 |
|---|---|
| Create the GitHub repository | <https://github.com/ctrl-routing-Mosesgarlic/migrater> opens without signing in |
| Add the remote | `git remote -v` shows `origin` pointing at it |
| Push the work | `main` on GitHub is at commit `cdeb169` or later |
| Read the CI result | all 14 jobs passed on `cdeb169`, which closed rows 09, 19, 20, 21 and 31 |
| Put the repository URL in `Cargo.toml` | `repository = "https://github.com/ctrl-routing-Mosesgarlic/migrater"` is under `[workspace.package]`, and all seven published crates use it |

## Let others open issues, but not pull requests

**Why:** everyone may report faults, and only you and people you invite change the code. In a public repository nobody else can push, but anyone could still open a pull request.

**Do:**

1. Open <https://github.com/ctrl-routing-Mosesgarlic/migrater/settings>. Under **Features**, find **Pull requests** and select **Collaborators only**. Do not switch pull requests off: Dependabot and the release workflow use them.
2. On the same page, leave **Issues** ticked.
3. Open <https://github.com/ctrl-routing-Mosesgarlic/migrater/settings/access>. Only people who may change the code should be listed.
4. Open <https://github.com/ctrl-routing-Mosesgarlic/migrater/settings/rules/new?target=branch>. Name it `main`, set **Enforcement status** to **Active**, add the default branch as the target, tick **Restrict deletions** and **Block force pushes**, and choose **Create**.
5. Open <https://github.com/ctrl-routing-Mosesgarlic/migrater/settings/rules/new?target=tag>. Name it `versions`, set it to **Active**, add the pattern `v*` as the target, tick **Restrict updates**, **Restrict deletions** and **Block force pushes**, and choose **Create**. A published version tag can then never move.

6. Open <https://github.com/ctrl-routing-Mosesgarlic/migrater/settings/security_analysis> and enable **Private vulnerability reporting**. `SECURITY.md` sends people to that form, and it exists only once this is on.

**Check:** in a private browser window, <https://github.com/ctrl-routing-Mosesgarlic/migrater/issues/new/choose> shows the two forms after signing in with another account, and that account cannot open a pull request.

## 1. Make a crates.io account and token

**Why:** the first version of each crate has to be published by hand. Trusted publishing (step 3) only works for crates that already exist.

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

## 2. Publish the seven crates once

**Why:** this puts Migrater on crates.io. **It cannot be undone.** A version can be yanked, but never deleted or replaced.

All seven names were free on 2026-12-25. Rehearse first; this uploads nothing:

```sh
git switch main
git status --short
cargo publish --workspace --dry-run --locked
```

`git status` should list nothing except `real_test/`, your own test folder.

Publish from the tag, so that crates.io gets exactly what CI tested: `git switch --detach v0.1.2`, and afterwards `git switch implementation`. Versions 0.1.0 and 0.1.1 were tagged but never published, so 0.1.2 is the first one there.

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

It prints `0.1.2`. `~/.cargo/bin` holds one new program, `cargo-db`.

**Closes:** part of 32.

## 3. Turn on trusted publishing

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

Then delete the token from step 1 at <https://crates.io/settings/tokens> and run `cargo logout`.

**Check:** each of the seven settings pages lists the repository and `release.yml`.

**Closes:** part of 32.

## 4. Switch the release workflow on

**Why:** `release.yml` is off on purpose. Before step 3 it could only fail, as it did on `9e3deac`.

**Do:**

1. Open <https://github.com/ctrl-routing-Mosesgarlic/migrater/settings/variables/actions>, choose **New repository variable**, name it `CRATES_IO_READY`, and give it the value `true`.
2. Open <https://github.com/ctrl-routing-Mosesgarlic/migrater/settings/actions>. Under **Workflow permissions**, tick **Allow GitHub Actions to create and approve pull requests**, then **Save**.

After the next push to `main` with a change to a crate, the workflow opens a pull request with the new version and changelog. Merging it publishes that version.

**Check:** the `release` run for that push is green, and the pull request is there.

**Closes:** 32, together with steps 2 and 3. Tell me when it is green, and I will record it.
