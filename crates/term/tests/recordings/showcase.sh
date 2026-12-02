#!/bin/sh
# Deterministic output exercising colors, attributes, wide characters,
# cursor movement and the alternate screen.
printf '\033[1;31mbold red\033[0m \033[4munderline\033[0m \033[38;2;255;128;0mtruecolor\033[0m\r\n'
printf 'wide: 界面 emoji: 🚀 combining: é\r\n'
printf '\033[42m   \033[0m bg-only cells\r\n'
printf 'progress: 10%%\rprogress: 100%%\r\n'
printf '\033[?1049h\033[2J\033[Halternate screen\033[?1049l'
printf 'after alternate screen\r\n'
