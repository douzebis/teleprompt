# SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
#
# SPDX-License-Identifier: MIT

# Run with: bash --norc -i jobs-probe.sh (interactive: job control on)
set -m
sleep 100 &
sleep 101 &
kill -STOP $!; sleep 0.2          # job 2 stopped
echo "jobs -s in \$( ): [$(jobs -s)]"
jobs %+ >/dev/null 2>&1; echo "jobs %+ exit: $?"
jobs %2 >/dev/null 2>&1; echo "jobs %2 exit: $?"
jobs %9 >/dev/null 2>&1; echo "jobs %9 exit: $?"
echo "jobs -s -p %2: [$(jobs -s -p %2 2>&1)]"
echo "jobs -s -p %1 (running): [$(jobs -s -p %1 2>&1)] exit ${PIPESTATUS[0]}"
kill -KILL %1 %2 2>/dev/null
