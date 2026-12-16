# SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
#
# SPDX-License-Identifier: MIT

import sys; sys.path.insert(0, '.')
from harness import Term
BIN = ['./rl/target/debug/rl']
t = Term(BIN, 40, 12)
def show(tag):
    print(f'--- {tag} cursor={t.screen.cursor.x},{t.screen.cursor.y}')
    print(t.text())
show('start')
for key in ['cn','cn','cn','cn','up','up','up','up','cp','cn']:
    t.send(key); show(key)
t.close()
