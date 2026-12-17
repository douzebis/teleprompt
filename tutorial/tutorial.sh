echo "Hello! This command was typed in advance; you just ran it."
mkdir -p playground && cd playground
echo "Edit me: change these words, then press Enter."
#{
for fruit in apple banana cherry; do
  echo "I like $fruit"
done
#}
sleep 60   # press Ctrl-C to stop me
echo "Find me with Ctrl-R"
echo "That was the last command of the script."
