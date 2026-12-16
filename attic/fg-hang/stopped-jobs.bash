# SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
#
# SPDX-License-Identifier: MIT

# The stopped jobs of the session, for teleprompt's driver (spec 0001 S5):
# prints "CURRENT N1 N2 ...", CURRENT being 1 if Bash has a current job,
# 0 if not, followed by the numbers of the stopped jobs. A job counts
# only while it lives: a terminated job stays in Bash's table until Bash
# reports it, and `jobs %+` alone would still answer for it. A stopped job with
# CURRENT 0 is Bash's fork-window bug (fg: current: no such job).
#
# The job numbers are read from the "[N]" at the start of `jobs -s` lines,
# the only place Bash prints them; each is then verified: `jobs -p %N` must
# give a pid listed by `jobs -s -p` (the stopped jobs' leaders). A line of a
# job's own command text that looks like "[9]" can therefore only yield a
# number that is really a stopped job's.
__tp_stopped_jobs() {
    local current=0 line n pid
    local -A stopped_pid=() seen=()
    local -a numbers=()
    local -A live_pid=()
    for pid in $(jobs -s -p); do
        stopped_pid[$pid]=1
        live_pid[$pid]=1
    done
    for pid in $(jobs -r -p); do
        live_pid[$pid]=1
    done
    pid=$(jobs -p %+ 2>/dev/null) && [[ -n ${live_pid[$pid]-} ]] && current=1
    while IFS= read -r line; do
        [[ $line =~ ^\[([0-9]+)\] ]] || continue
        n=${BASH_REMATCH[1]}
        [[ -n ${seen[$n]-} ]] && continue
        seen[$n]=1
        pid=$(jobs -p "%$n" 2>/dev/null) || continue
        [[ -n ${stopped_pid[$pid]-} ]] && numbers+=("$n")
    done < <(jobs -s)
    printf '%s' "$current${numbers[*]:+ ${numbers[*]}}"
}
