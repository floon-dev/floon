#!/bin/bash
# The databases the live tests read, in Docker.
#
#   seed.sh up     starts them: MySQL, MariaDB and PostgreSQL
#   seed.sh        seeds them afresh, and a SQLite file; run before each
#                  run of live.rs, which changes them
#   seed.sh down   removes them
#
# Then, for live.rs, e.g.:
#   FLOON_TEST_MYSQL=mysql://root:pw@127.0.0.1:53307/shop \
#     cargo test -p database --test live -- --ignored --exact mysql
# changes.rs makes tables of its own in the database `changes`:
#   FLOON_TEST_DATABASE=postgres://postgres:pw@127.0.0.1:55432/changes \
#     cargo test -p database --test changes -- --ignored
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
sqlite=${FLOON_TEST_SQLITE:-$here/../../../../target/floon-test.sqlite}

case "${1:-seed}" in
up)
    docker run -d --name floon-test-mysql -p 127.0.0.1:53307:3306 \
        -e MYSQL_ROOT_PASSWORD=pw -e MYSQL_DATABASE=shop mysql:8.4
    docker run -d --name floon-test-maria -p 127.0.0.1:53306:3306 \
        -e MARIADB_ROOT_PASSWORD=pw -e MARIADB_DATABASE=shop mariadb:lts
    docker run -d --name floon-test-pg -p 127.0.0.1:55432:5432 \
        -e POSTGRES_PASSWORD=pw -e POSTGRES_DB=shop postgres:16-alpine
    echo "Waiting for them…"
    until docker exec floon-test-mysql mysqladmin -uroot -ppw ping --silent 2>/dev/null \
        && docker exec floon-test-maria mariadb-admin -uroot -ppw ping --silent 2>/dev/null \
        && docker exec floon-test-pg pg_isready -q -U postgres 2>/dev/null; do
        sleep 1
    done
    # Up once the server answers on its port too, not only its socket.
    sleep 5
    "$0" seed
    ;;
seed)
    docker exec -i floon-test-mysql mysql -uroot -ppw shop < "$here/mysql.sql" 2>&1 | grep -v Warning || true
    docker exec -i floon-test-maria mariadb -uroot -ppw shop < "$here/mariadb.sql" 2>&1 | grep -v Warning || true
    docker exec -i floon-test-pg psql -q -U postgres shop < "$here/postgres.sql" 2>&1 | grep -v NOTICE || true
    docker exec floon-test-mysql mysql -uroot -ppw -e "CREATE DATABASE IF NOT EXISTS changes" 2>&1 | grep -v Warning || true
    docker exec floon-test-maria mariadb -uroot -ppw -e "CREATE DATABASE IF NOT EXISTS changes"
    docker exec floon-test-pg psql -q -U postgres -tAc "SELECT 1 FROM pg_database WHERE datname = 'changes'" | grep -q 1 \
        || docker exec floon-test-pg psql -q -U postgres -c "CREATE DATABASE changes"
    rm -f "$sqlite"
    sqlite3 "$sqlite" < "$here/sqlite.sql"
    echo "Seeded. SQLite: FLOON_TEST_SQLITE=$(realpath "$sqlite")"
    ;;
down)
    docker rm -f floon-test-mysql floon-test-maria floon-test-pg
    ;;
*)
    echo "seed.sh [up|seed|down]" >&2
    exit 2
    ;;
esac
