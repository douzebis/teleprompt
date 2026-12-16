# SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
#
# SPDX-License-Identifier: MIT

import sys; sys.path.insert(0,'.')
from harness import Term, fresh
BIN=[sys.argv[1]]
for cols in (40, 80):
  for k in (3, 4, 14):
    f = fresh(BIN, k, cols, 24)
    t = Term(BIN+[str(k)], cols, 24)
    t.send('ca'); a = (t.screen.cursor.x, t.screen.cursor.y)
    t.send('ce'); b = (t.screen.cursor.x, t.screen.cursor.y)
    # move left 3 chars and insert Z, then check text
    for _ in range(3): t.send('\x02')
    t.send('Z')
    txt = t.text()
    t.close()
    print(cols, k, 'home', a, 'end', b, 'fresh-end', f[1], 'end ok' if b == f[1] else 'END MISMATCH')
    print('   after Z:', txt.splitlines()[-1] if k != 14 else txt.splitlines()[-1])
