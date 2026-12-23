#!/bin/sh
# Writes into this machine's global git configuration the lines Gluono writes
# (work file 3.3), with the lab's credential helper in the place of
# `gluono credential`, and a lab identity for commits.
#
#   configure_git.sh <service>        configure_git.sh http://127.0.0.1:47321
#
# Run inside a lab machine, never on a developer's host.
set -eu
service="${1:?usage: configure_git.sh <service>}"
helper=/lab/credential_helper.sh

git config --global user.name "Lab User"
git config --global user.email "user@lab.invalid"
git config --global init.defaultBranch main

git config --global filter.lfs.clean "git-lfs clean -- %f"
git config --global filter.lfs.smudge "git-lfs smudge -- %f"
git config --global filter.lfs.process "git-lfs filter-process"
git config --global filter.lfs.required true

for host in https://github.com "$service"; do
    git config --global --unset-all "credential.$host.helper" || true
    git config --global --add "credential.$host.helper" ""
    git config --global --add "credential.$host.helper" "$helper"
done

git config --global --unset-all url.https://github.com/.insteadOf || true
git config --global --add url.https://github.com/.insteadOf git@github.com:
git config --global --add url.https://github.com/.insteadOf ssh://git@github.com/
