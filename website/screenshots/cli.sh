#!/bin/bash
# floon's commands, for the staged floon: SET=logbook ./cli.sh plugin list
source "$(dirname "$0")/env.sh"
cd "${AT:-$STAGE/home}" && staged "$STAGE/bin/floon" "$@"
