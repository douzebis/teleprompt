# SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
#
# SPDX-License-Identifier: MIT

set +H
set +o history
PS1= PS2= PS0=
__tp_seq=0 __tp_st=0 __tp_ul=
__tp_restore() { return "$__tp_st"; }
PROMPT_COMMAND='__tp_st=$? __tp_ul=$_; printf "%s\0%s\0%s\0" "$__tp_seq" "$__tp_st" "$PWD" >&201'
