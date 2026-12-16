# SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
#
# SPDX-License-Identifier: MIT

import sys; sys.path.insert(0,'.')
from harness import Term
t = Term([sys.argv[1], '14'], 40, 24)
for _ in range(25): t.send('up')
print('cursor', t.screen.cursor.x, t.screen.cursor.y); print(t.text().splitlines()[:3])
t.send('Q'); print('after Q top rows', t.text().splitlines()[:3])
t.send('up'); t.send('up'); t.send('up'); t.send('up'); t.send('up')
print('after more ups', t.text().splitlines()[:2], t.text().splitlines()[-1])
