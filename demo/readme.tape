# The README's demo (spec 0001 S13): "Who's hammering our server?",
# teleprompt on the left, its beats and the keys pressed on the right
# (demo/stage). The beats follow the session (spec 0003 S8). Made by
# `nix-build -A readme-gif`.

Output readme.gif
Require tmux
Set Shell "bash"
Set FontFamily "JetBrains Mono"
Set FontSize 15
Set Width 1240
Set Height 690
Set Padding 12
Set Theme "Catppuccin Mocha"
Set TypingSpeed 75ms

Hide
Type "export HOME=$(mktemp -d) PS1='$ '; clear; ./stage"
Enter
Sleep 2.5s
Show

# The splash, and the first hint.
Sleep 3.5s

# cd: the prompt follows.
Sleep 1.5s
Enter
Sleep 1.5s
Sleep 2s

# wc
Enter
Sleep 2s

# Who is hammering us?
Sleep 1.5s
Enter
Sleep 3s

# Edit live: -f1 becomes -f7.
Sleep 1.5s
Up
Sleep 0.8s
Ctrl+A
Sleep 0.4s
Right 13
Sleep 0.4s
Backspace
Type "7"
Sleep 0.8s
Enter
Sleep 3s

# less, a search, q.
Sleep 1.2s
Enter
Sleep 1.5s
Type "/login"
Enter
Sleep 2s
Type "q"
Sleep 1s

# (end): an audience question, typed.
Sleep 1.5s
Type "grep -c ' 401 ' access.log"
Sleep 0.6s
Enter
Sleep 1.5s
Sleep 3.5s
