# SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
#
# SPDX-License-Identifier: MIT

# Run with: bash --norc -i stopped-jobs-test.sh
set -m
source ./stopped-jobs.bash
expect() { local got; got=$(__tp_stopped_jobs); [[ $got == "$1" ]] && echo "ok   $2: [$got]" || echo "FAIL $2: got [$got], want [$1]"; }
expect "0" "no jobs"
sleep 100 &
expect "1" "one running job (current, nothing stopped)"
{ sleep 101
[9] fake line
} &
kill -STOP -- -$!; sleep 0.3
expect "1 2" "job 2 stopped, its text holds a fake [9] line"
kill -KILL -- -$! %1 2>/dev/null; sleep 0.3
expect "0" "all gone"
