#!/bin/bash
# This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
# If a copy of the MPL was not distributed with this file, You can obtain one at
# https://mozilla.org/MPL/2.0/.

# Deletes the superseded GitHub Actions caches of one configuration, for the workflows that save a cache under a new key
# each run (the dependencies built with vcpkg). Run it on main, after the cache was saved.
#
#   tools/prune-caches.sh KEY_PREFIX CURRENT_KEY
#
# What is deleted: the caches of the ref whose key is KEY_PREFIX followed by what a cache of this configuration has after
# it, and that are not CURRENT_KEY. That is POOL (an extended regular expression; by default the SHA-256 that hashFiles
# gives, the run and the attempt: `<64 hex digits>-<run>-<attempt>`). The configurations of a workflow can have prefixes
# that start the same (`...-libcxx-19-` and `...-libcxx-19-tsan-`): matching the whole rest of the key keeps one
# configuration from deleting the cache of the other.
#
# Jobs of one run that share a configuration (the Linux jobs gcc-x64 and gpu, libcxx and asan) each try to delete the
# same old caches: one that another job deleted first is not an error.
#
# Needs GH_TOKEN, GITHUB_REPOSITORY and GITHUB_REF (a workflow has them) and gh.

set -uo pipefail

prefix=${1:?usage: prune-caches.sh KEY_PREFIX CURRENT_KEY}
current=${2:?usage: prune-caches.sh KEY_PREFIX CURRENT_KEY}
default_pool='[0-9a-f]{64}-[0-9]+-[0-9]+'
pool=${POOL:-$default_pool}

# Sorted by creation, so that the 100 newest are the ones that are listed.
ids=$(gh cache list --repo "$GITHUB_REPOSITORY" --ref "$GITHUB_REF" --key "$prefix" --sort created_at --order desc \
    --limit 100 --json id,key \
    --jq ".[] | select(.key != \"$current\" and (.key | startswith(\"$prefix\")) and
                       (.key[(\"$prefix\" | length):] | test(\"^($pool)\$\"))) | .id") || exit 1

for id in $ids; do
    if ! out=$(gh cache delete "$id" --repo "$GITHUB_REPOSITORY" 2>&1); then
        case $out in
        *"Could not find a cache"* | *"HTTP 404"*) ;; # another job of this run deleted it
        *)
            # A cache that stays is no reason to fail a job that built and tested.
            echo "::warning::could not delete cache $id: $out"
            ;;
        esac
    fi
done
