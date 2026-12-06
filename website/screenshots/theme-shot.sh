#!/bin/bash
# Restarts the stage in another color scheme of the terminal and takes a
# picture of the shop's first tab with a few commands run.
#   theme-shot.sh <palette> <dark|light> <name>
cd "$(dirname "$0")"
./stage.sh stop; sleep 2
./stage.sh look set org.gnome.Ptyxis.Profile:/org/gnome/Ptyxis/Profiles/floonshots/ palette "$1"
./stage.sh look set org.gnome.Ptyxis interface-style "$2"
./stage.sh start 160 45; sleep 8
python3 keys.py click 15 4 , wait 1 , click 60 20 , wait 0.3 , text 'git log --oneline -6 && git status --short' , key enter , wait 0.6 \
  , click 105 10 , wait 0.3 , text 'npm run dev' , key enter , wait 0.6 , click 105 30 , wait 0.3 , text 'npm test' , key enter , wait 3 , click 60 20 , wait 0.5
python3 shot.py "$3"
