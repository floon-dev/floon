# Stands in for an agent: works, until the file "$1" is there; then it asks.
i=0
printf '\n> %s\n\n' "$2"
while [ ! -e "$HOME/$1" ]; do i=$((i+1)); printf '\r* Working %s' $i; sleep .25; done
printf '\n Bash command\n\n   npm test -- cart\n   Run the tests of the cart\n\n Do you want to proceed?\n ❯ 1. Yes\n   2. No\n'
read -r x
