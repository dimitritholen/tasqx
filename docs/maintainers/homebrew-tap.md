# The Homebrew tap

`brew install tasqx` is the one install route that can switch Tab completion on
without the user doing anything or reading anything (D57): brew owns directories
the shell already reads, and it knows the final path of the binary — which is the
part a release archive cannot know, because clap bakes `current_exe()` into the
registration script it generates.

**homebrew-core is not a route this can take.** It requires an OSI-approved
license and tasqx is FSL-1.1-MIT. That is a licensing consequence, not an
oversight, and it means a tap is the whole distribution story rather than a step
towards being in core.

## Creating it, once

A tap is a GitHub repository named `homebrew-<name>`, and nothing else:

```console
gh repo create dimitritholen/homebrew-tasqx --public --description "Homebrew tap for tasqx"
brew tap dimitritholen/tasqx
brew trust dimitritholen/tasqx
```

`brew tap` rather than `git clone`, and that is not a style preference:
`brew audit` and `brew style` **refuse a formula that is not inside a tap** —
`Homebrew requires formulae to be in a tap, rejecting: <path>` — and a clone in
an arbitrary directory is not one. Tapping puts the working copy under
`$(brew --repository)/Library/Taps/dimitritholen/homebrew-tasqx`, which is a
normal git checkout you commit and push from, and which the checks below accept.

`brew trust` because Homebrew 6 loads no Ruby from a third-party tap nobody
trusted ([Tap Trust](https://docs.brew.sh/Tap-Trust)): `brew style` and
`brew audit` refuse the formula until the tap or the formula is trusted. Whole-tap
trust fits the maintainer, who writes everything in it. The tap's own CI runs the
same `brew trust dimitritholen/tasqx` before its checks.

Users need neither command. `brew install dimitritholen/tasqx/tasqx` names the
formula in full, which taps the repository on the way past and trusts that one
formula, so `brew upgrade tasqx` keeps working after it. Only a user who taps
first and installs by the short name needs
`brew trust --formula dimitritholen/tasqx/tasqx`; the README and Getting
Started say so.

## Per release

The formula holds a version and three checksums, so it is **generated from the
published release** rather than kept in this repository. A checked-in copy would
be right for exactly one tag and quietly wrong after that.

Generate it into the tap, **check it, and only then push** — in that order. The
formula is never reviewed by anybody: it is regenerated per tag and never lands
in this repository, so the checks below are the only reading it gets, and a push
before them publishes whatever came out.

```console
TAP="$(brew --repository)/Library/Taps/dimitritholen/homebrew-tasqx"
scripts/brew-formula.sh v0.2.0 > "$TAP/Formula/tasqx.rb"

brew style dimitritholen/tasqx/tasqx
brew audit --formula --skip-style dimitritholen/tasqx/tasqx
brew install --build-from-source dimitritholen/tasqx/tasqx && brew test tasqx

cd "$TAP" && git commit -am "tasqx 0.2.0" && git push
```

By NAME, not by path: `brew audit --formula ./Formula/tasqx.rb` is rejected
outright on current Homebrew, which is why the tap has to exist first.

**The same checks, without a local brew.** On a machine that cannot run brew
(the first formula shipped from Windows), the check-before-publish order is
kept by geometry instead: the generated formula is pushed to a *branch* of the
tap, the tap's own CI (`.github/workflows/ci.yml` there) runs these exact four
commands on ubuntu and macos runners, and only a green run merges to `main` —
the branch `brew tap` actually serves. Either form is fine; what is not fine
is a formula reaching `main` that nothing has installed (D77).

The sums come from the `.sha256` files the release workflow publishes beside each
archive, so they cannot disagree with what a user downloads. A tag with no
release fails the script instead of producing a formula with dead URLs.

## The bump token

`release.yml` opens the tap and bucket pull requests with the
`PACKAGE_REPOS_TOKEN` secret: a fine-grained PAT with contents and
pull-requests read/write on `dimitritholen/homebrew-tasqx` and
`dimitritholen/scoop-tasqx`. Fine-grained PATs expire. The `package-token`
job checks it before the release is published and fails the run, naming the
secret, when GitHub rejects it; it warns in the run when fewer than 30 days
are left (D295). To rotate it:

```console
GH_TOKEN=<new token> scripts/package-token-check.sh
gh secret set PACKAGE_REPOS_TOKEN --repo dimitritholen/tasqx
```

Then re-run the failed jobs of the release run. A dispatch run of
`release.yml` rehearses the check, the clones and the render against the
newest release without publishing anything.

## The Linux glibc floor

The Linux release binary links the system glibc of the runner it was built on
(`ubuntu-latest`). To re-derive the floor from a release binary:

```console
objdump -T tasqx | grep -o 'GLIBC_[0-9.]*' | sort -uV | tail -1
```

## What the checks are each for

`brew test` is where the claim this formula exists to make gets checked: it reads
the installed `_tasqx` back and asserts the path inside it is the binary brew
installed. That is the one thing no test before install time can see, and the one
thing that being wrong would make the completion files useless while looking
perfectly well-formed.
