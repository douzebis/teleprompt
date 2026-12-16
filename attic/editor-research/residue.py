# SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
#
# SPDX-License-Identifier: MIT

import sys; sys.path.insert(0, '.')
from harness import Term, fresh
BIN = [sys.argv[1]]
N = 16
def run(cols, rows, reps):
    fr = {k: fresh(BIN, k, cols, rows)[0] for k in range(N)}
    fails = []; checks = 0
    for rep in range(reps):
        t = Term(BIN, cols, rows)
        idx = 0
        seq = ['cn']*15 + ['cp']*15 + ['pgdn','pgdn','pgup','pgup'] + ['cn']*13 + ['cn','cp','cp','cn','cn']
        for key in seq:
            t.send(key)
            idx = {'cn': min(idx+1, N-1), 'cp': max(idx-1, 0), 'pgdn': min(idx+10, N-1), 'pgup': max(idx-10, 0)}[key]
            checks += 1
            if t.text() != fr[idx]:
                fails.append((rep, key, idx, t.text(), fr[idx]))
        t.close()
    return checks, fails
for cols, rows in [(40, 24), (80, 24)]:
    checks, fails = run(cols, rows, int(sys.argv[2]))
    print(f'{cols}x{rows}: {checks} checks, {len(fails)} residue failures; failing idx: {sorted(set(f[2] for f in fails))}')
    if fails:
        rep, key, idx, got, exp = fails[0]
        print(f'first failure: rep {rep} key {key} -> idx {idx}\n--- got\n{got}\n--- expected (fresh)\n{exp}')
