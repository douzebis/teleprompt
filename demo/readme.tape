# The README's demo (spec 0001 S13): "Who's hammering our server?",
# teleprompt on the left, hints and keys on the right (demo/stage). Ctrl+]
# shows the next hint (keycast swallows it). Make it with demo/make-gif or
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
Ctrl+]
Sleep 1.5s
Enter
Sleep 1.5s
Ctrl+]
Sleep 2s

# wc
Enter
Sleep 2s

# Who is hammering us?
Ctrl+]
Sleep 1.5s
Enter
Sleep 3s

# Edit live: -f1 becomes -f7.
Ctrl+]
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
Ctrl+]
Sleep 1.2s
Enter
Sleep 1.5s
Type "/login"
Enter
Sleep 2s
Type "q"
Sleep 1s

# (end): an audience question, typed.
Ctrl+]
Sleep 1.5s
Type "grep -c ' 401 ' access.log"
Sleep 0.6s
Enter
Sleep 1.5s
Ctrl+]
Sleep 3.5s
