# SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
#
# SPDX-License-Identifier: MIT

set +H
set +o history
PS1= PS2= PS0=
__tp_seq=0
__tp_restore() { return "$__tp_st"; }
PROMPT_COMMAND='__tp_st=$? __tp_ul=$_
while :; do
  printf "%s\0%s\0%s\0" "$__tp_seq" "$__tp_st" "$PWD" >&201
  IFS= read -r -d "" -u 200 __tp_seq && IFS= read -r -d "" -u 200 __tp_c || exit 99
  __tp_restore "$__tp_ul"
  eval -- "$__tp_c"
  __tp_st=$? __tp_ul=$_
done'
