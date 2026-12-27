# Runs inside the container `restore`, for `deploy_harm.py`. Kills `backup`
# before its first command, before its second one, and so on to the end, as when
# the VPS loses its power. After each it does what the next `./inupm start` does,
# and looks whether files and database still belong together.
set -uo pipefail
cat > /tmp/kill.sh << 'END'
set -T
trap '[ "$BASH_SUBSHELL" != 0 ] || [ "$((KILL_NOW = ${KILL_NOW:-0} + 1))" != "$KILL_AT" ] || { echo "$BASH_COMMAND" > /tmp/killed; kill -9 -1; kill -9 $$; }' DEBUG
END
STATE=/backup/state
bad=0
query() { psql -XqAt -v ON_ERROR_STOP=1 "$@"; }
wrong() {
  echo "WRONG after \"$what\" was killed before \"$(cat /tmp/killed)\" ($n): $*"
  bad=1
}
# Both halves hold one word each: "present", or "stored" for what a restore brings.
pair() { echo "$(query -d "$2" -c 'SELECT word FROM marker' 2>&1)/$(cat "/files/$1/marker" 2>&1)"; }
mark() {
  query -c 'DROP TABLE IF EXISTS marker' -c "CREATE TABLE marker AS SELECT '$1'::text AS word" 2> /dev/null
  echo "$1" > /files/now/marker
}
clean() {
  rm -f "$STATE/turning" "$STATE/aside"
  backup turn 2> /dev/null
}

# What is there before each kill

fetched() {
  clean
  mark present
  query -d postgres -c 'CREATE DATABASE inupm_new TEMPLATE inupm'
  query -d inupm_new -c "UPDATE marker SET word = 'stored'"
  cp -a /files/now /files/new
  echo stored > /files/new/marker
  echo "new old" > "$STATE/turning"
}
turned() {
  fetched
  backup turn 2> /dev/null
}
running() {
  clean
  mark present
}

holds() {
  backup turn 2> /tmp/said || wrong "it does not start: $(tail -n 2 /tmp/said)"
  local now
  now=$(pair now inupm)
  case $now in present/present | stored/stored) ;; *) wrong "files and database differ: $now" ;; esac
  [ ! -e "$STATE/turning" ] || wrong "it never ends"
  if [ -e "$STATE/aside" ]; then
    [ "$(pair old inupm_old)" = present/present ] || wrong "aside is $(pair old inupm_old)"
    [ "$now" = stored/stored ] || wrong "aside is what runs"
  else
    [ "$(ls /files)" = now ] || wrong "left over: $(ls /files | xargs)"
    [ "$(query -d postgres -c "SELECT count(*) FROM pg_database WHERE datname LIKE 'inupm\\_%'")" = 0 ] ||
      wrong "a database is left over"
  fi
  echo "$now$([ ! -e "$STATE/aside" ] || echo " and the old one aside")" >> /tmp/ends
}
# What is stored counts only if it is whole, and nothing is in the way of the next.
counts() {
  [ ! -e /backup/dump ] || pg_restore --list /backup/dump/inupm.dump > /dev/null || wrong "half a dump"
  echo "the next one is good" >> /tmp/ends
}
one_more() {
  backup now > /tmp/said 2>&1 || wrong "the next backup fails: $(tail -n 3 /tmp/said)"
  [ "$(restic --quiet snapshots --no-lock --tag new --json)" = "[]" ] || wrong "something half is left"
}

# $1: how to prepare. $2: what has to hold. $3: from which command on. $4: how many
# at a time. The rest: what is killed.
each() {
  local prepare=$1 look=$2 step=$4
  n=$3
  shift 4
  what=$*
  : > /tmp/ends
  while true; do
    $prepare
    echo nothing > /tmp/killed
    if BASH_ENV=/tmp/kill.sh KILL_AT=$n backup "$@" > /tmp/out 2>&1; then
      $look
      break
    fi
    [ "$(cat /tmp/killed)" != nothing ] || {
      wrong "it fails by itself: $(tail -n 3 /tmp/out)"
      break
    }
    $look
    n=$((n + step))
  done 2> /dev/null
  echo "  $what, killed before command $n at the latest: $(sort /tmp/ends | uniq -c | xargs)"
}

each fetched holds 1 1 turn
each turned holds 1 1 drop
each turned holds 1 1 undo
clean
mark stored
each true counts 60 7 now
one_more
id=$(backup last)
each running holds 25 9 fetch "$id"
clean
query -c 'DROP TABLE marker'
rm -f /files/now/marker
exit $bad
