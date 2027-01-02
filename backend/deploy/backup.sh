#!/bin/bash
# Runs inside the container of backups, and is not started by hand: `./inupm` on
# the VPS does that. The order of everything here is explained in sections 68
# and 69 of docs/ARCHITECTURE.md.
set -euo pipefail

export LC_ALL=C
export PGCONNECT_TIMEOUT=10 PGOPTIONS='-c client_min_messages=warning'
export RESTIC_CACHE_DIR=/backup/cache TMPDIR=/backup/tmp
STATE=/backup/state
DUMP=/backup/dump
# Free space that a dump or a restore must leave for the database.
RESERVE_KB=$((1024 * 1024))
# Less than the day after which the server removes unused files for good, so
# that no file of the dump can be gone before it is copied.
LONGEST=20h

say() { echo "$(date '+%F %T') $*" >&2; }
fail() {
  say "FAILED: $*"
  # Only for what `status` is about.
  [ -z "${IS_BACKUP:-}" ] || { echo "$*" > "$STATE/reason"; } 2> /dev/null || true
  exit 1
}
tell() {
  printf '%s\n%s\n' "$1" "$2" | inupm-server notify && return
  say "The mail about this did not go out. Look at INUPM_SMTP_URL and INUPM_ADMIN_MAIL in .env"
  return 1
}
remember() {
  # On the disk itself, so that a VPS without power does not forget it.
  { echo "$2" > "$STATE/$1.new" && sync "$STATE/$1.new"; } 2> /dev/null &&
    mv "$STATE/$1.new" "$STATE/$1" && sync "$STATE" && return
  say "The disk is full, so that even \"$1\" could not be noted"
  return 1
}
# An empty note is one that a full disk swallowed.
recall() {
  local note
  note=$(cat "$STATE/$1" 2> /dev/null) || true
  echo "${note:-${2:-0}}"
}

# Whether a time is so many seconds ago. One from the future was noted by a wrong
# clock, and counts as long ago.
is_past() {
  local age=$(($(date +%s) - $1))
  [ "$age" -ge "$2" ] || [ "$age" -lt 0 ]
}

vault() { vault_within "$LONGEST" "$@"; }
# Only reads, so it neither waits for a backup nor for a lock that one left.
look() { vault --no-lock "$@"; }
# $1: after how long to give up.
vault_within() {
  timeout "$1" restic --quiet \
    -o "sftp.args=-i /ssh/key -o UserKnownHostsFile=/ssh/known_hosts -o BatchMode=yes -o ConnectTimeout=20 -o ServerAliveInterval=30" "${@:2}"
}
# Longer than any of these takes, so that a database that hangs is noticed.
query() { timeout 1h psql --no-psqlrc --quiet --tuples-only --no-align --set ON_ERROR_STOP=1 "$@"; }
free_kb() { df -Pk "$1" | awk 'NR == 2 { print $4 }'; }
# The newest good backup: its ID, and who made it. One from the future was made by
# a wrong clock and would be the newest for years.
newest() {
  local all time host id
  all=$(look snapshots --tag good --group-by '' --json) || return
  { grep -o '"\(time\|hostname\|short_id\)":"[^"]*"' <<< "$all" || true; } | cut -d '"' -f 4 | paste - - - |
    while read -r time host id; do
      time=$(date -d "$time" +%s)
      [ "$time" -gt $(($(date +%s) + 3600)) ] || echo "$time $id $host"
    done | sort -n | tail -n 1 | cut -d ' ' -f 2-
}
place() { printf %s "$RESTIC_REPOSITORY" | sha256sum | cut -c 1-64; }
# The time and the ID of the last good backup, or 0 if there is none at this place.
last_good() {
  local time id at
  read -r time id at <<< "$(recall good)"
  if [ "$at" != "$(place)" ] || [ "$time" -gt $(($(date +%s) + 3600)) ]; then time=0; fi
  echo "$time $id"
}
# How many parts of files that the database $1 names are not in the folder $2.
# Only of files that something needs, as in src/files/cleaning.rs: an upload that
# is cancelled is gone at once.
missing() {
  local requests
  # A database from before an update, or of an older backup, has no such table yet.
  requests=$(query -d "$1" -c "
    SELECT 'UNION SELECT workspace_id, file_id FROM approval_files'
    WHERE to_regclass('approval_files') IS NOT NULL") || return
  query -d "$1" -c "
    SELECT p.blob FROM file_parts p WHERE (p.workspace_id, p.file_id) IN (
      SELECT workspace_id, file_id FROM message_files
      UNION SELECT workspace_id, file_id FROM scheduled_files
      UNION SELECT workspace_id, file_id FROM task_files
      $requests
      UNION SELECT workspace_id, photo_id FROM members
      UNION SELECT workspace_id, file_id FROM emoji)" |
    sort > "$TMPDIR/wanted" || return
  find "$2" -type f -printf '%f\n' | sort | comm -23 "$TMPDIR/wanted" - | wc -l
}

# $1 = wait: until another one is done.
take_lock() {
  exec 9> /backup/lock
  HAS_LOCK=yes
  flock -n 9 && return
  [ "${1:-}" = wait ] || fail "a backup is at work. Wait until ./inupm logs backup shows its end, or end it with ./inupm stop"
  say "Another backup or restore is at work. Waiting for its end"
  flock -w 72000 9 || fail "another backup or restore did not end within 20 hours"
}

# Between the two halves of an exchange nothing else may touch the data.
settled() {
  [ ! -e "$STATE/turning" ] || fail "a restore was cut off while it changed the data over. ./inupm start brings it to its end"
}

# Two installations at one place would hide and remove the backups of each other,
# and that of a new and empty one would be the newest.
is_ours() {
  local id host
  id=$(newest) || fail "the backups at this place cannot be listed"
  read -r id host <<< "$id"
  [ -z "$id" ] || [ "$host" = "inupm-$(recall me)" ] || [ "$id" = "$(recall adopted)" ] ||
    fail "the newest backup at this place, $id, was made by another installation, so nothing was stored. If this VPS takes the place of that one: ./inupm restore. Otherwise it needs a place of its own, such as another folder at the end of RESTIC_REPOSITORY"
}

# Whether the place can be used. $1 = make: a place that is still empty is set up.
# $1 = try: it may be empty.
reach() {
  [ -n "${RESTIC_REPOSITORY:-}" ] || fail "no place for backups is set. Fill in RESTIC_REPOSITORY in .env"
  [ -n "${RESTIC_PASSWORD:-}" ] || fail "RESTIC_PASSWORD in .env is empty"
  local code=0
  vault_within 2m --no-lock cat config > /dev/null 2> "$TMPDIR/said" || code=$?
  # That a new place is empty is no error.
  [ $code = 0 ] || [ $code = 10 ] || cat "$TMPDIR/said" >&2
  case $code in
    0) ;;
    10)
      [ -n "${1:-}" ] || fail "there are no backups at the place in RESTIC_REPOSITORY"
      [ "$(recall place)" != "$(place)" ] ||
        fail "the place in RESTIC_REPOSITORY is empty, though backups were there before. If that is right, set another place"
      [ "$1" = make ] || return 0
      say "The place is empty. Setting it up"
      vault init || fail "the place for backups could not be set up"
      ;;
    12) fail "RESTIC_PASSWORD is not the password of the backups at this place" ;;
    *) fail "the place for backups cannot be reached. Look at RESTIC_REPOSITORY and its keys in .env, and at the lines above" ;;
  esac
  if [ "${1:-}" = make ]; then
    [ "$(recall place)" = "$(place)" ] || remember place "$(place)"
    is_ours
  fi
  # Nobody else is at work here, so any lock at the place is from a killed run.
  # restic itself would only take it away after half an hour.
  [ -z "${HAS_LOCK:-}" ] || vault unlock --remove-all || true
}

# One consistent dump, whole or not there.
dump() {
  local free size gone
  rm -rf "$DUMP" "$DUMP.new"
  mkdir -p "$DUMP.new"
  size=$(query -c 'SELECT pg_database_size(current_database()) / 1024') ||
    fail "the database does not answer"
  free=$(free_kb /backup)
  [ "$free" -gt $((size + RESERVE_KB)) ] ||
    fail "the disk is too full for a dump: $((free / 1024)) MiB are free, $(((size + RESERVE_KB) / 1024)) MiB are needed"
  # What the database needs besides the dump when this is restored.
  echo "$size" > "$DUMP.new/size"
  # The limit ends the dump before it takes the last space from the database.
  # Not compressed, so that restic finds what did not change since yesterday.
  (
    ulimit -f $((free - RESERVE_KB)) &&
      timeout 6h pg_dump --format=custom --compress=none --file="$DUMP.new/inupm.dump"
  ) || fail "the database could not be dumped, so nothing was stored"
  # Read from the dump itself, because an update may have changed the database
  # since any other look.
  pg_restore --data-only --table _sqlx_migrations --file - "$DUMP.new/inupm.dump" |
    awk '$1 ~ /^[0-9]+$/ && $1 > newest { newest = $1 } END { print newest + 0 }' > "$DUMP.new/schema" ||
    fail "the dump cannot be read, so nothing was stored"
  [ "$(cat "$DUMP.new/schema")" != 0 ] || fail "the database holds nothing yet"
  gone=$(missing inupm /files/now) || fail "the files could not be compared with the database"
  remember gone "$gone"
  [ "$gone" = 0 ] || say "WARNING: $gone parts of files are gone from this VPS. An older backup may still have them"
  mv "$DUMP.new" "$DUMP"
}

# One backup. $1: one more tag.
now() {
  local code=0 id rule
  IS_BACKUP=yes
  take_lock wait
  settled
  rm -f "$STATE/reason"
  [ "$(recall me)" != 0 ] || remember me "$(od -An -N 4 -tx1 /dev/urandom | tr -d ' ')"
  reach make
  # What was stored but never proven whole. Below, all that is new becomes good.
  vault forget --tag new --group-by '' --unsafe-allow-remove-all || fail "what a cut off backup left could not be removed"
  [ -d /files/now ] || fail "there is no folder of files. Did the server ever start?"
  say "Dumping the database"
  dump
  say "Storing the dump and the files"
  vault backup --host "inupm-$(recall me)" --tag new --group-by paths \
    --exclude '*#*' "$DUMP" /files/now || code=$?
  rm -rf "$DUMP"
  case $code in
    0) ;;
    3) fail "some files could not be read, so this backup does not count" ;;
    124) fail "it took longer than $LONGEST. The next try goes on from there" ;;
    *) fail "the backup could not be stored. The lines above say why" ;;
  esac
  id=$(vault tag --json --tag new --set "good${1:+,$1}" | grep -o '"new_snapshot_id":"[0-9a-f]\{8\}' | cut -d '"' -f 4) ||
    fail "the backup could not be marked as good"
  # restic does not store again what its list says is there, even if that is gone.
  vault check --with-cache ||
    fail "backup $id was stored, but something that belongs to the backups is gone or damaged, so it may not be readable. docs/INSTALL.md says what to do"
  remember good "$(date +%s) $id $(place)"
  say "Backup $id is good"
  rule=(--group-by '' --keep-within 2d
    --keep-daily "${INUPM_BACKUP_DAYS:-7}"
    --keep-weekly "${INUPM_BACKUP_WEEKS:-4}"
    --keep-monthly "${INUPM_BACKUP_MONTHS:-6}")
  # The way back from an update needs the backup before it, however old that is.
  if ! vault forget --tag good --keep-tag before-update "${rule[@]}" ||
    ! vault forget --tag before-update --keep-last 3 --prune "${rule[@]}"; then
    say "Old backups could not be removed. This is tried again with the next one"
  fi
  look snapshots "$id" > /dev/null || {
    rm -f "$STATE/good"
    fail "the backup is not at its place any more. If the clock of this VPS is wrong (timedatectl), it was taken for an old one"
  }
}

# Reads the index and a random part of the data again.
check() {
  IS_BACKUP=yes
  take_lock wait
  rm -f "$STATE/reason"
  reach
  say "Checking what is stored"
  vault check --read-data-subset=2% || fail "what is stored is damaged or could not be read"
  remember checked "$(date +%s)"
  say "What is stored is whole"
}

# What only this container reads from .env.
settings() {
  local name
  [[ $INUPM_DOMAIN =~ ^[A-Za-z0-9.-]+$ ]] || fail "INUPM_DOMAIN is no domain such as chat.example.com, without https:// and without a slash"
  [[ ${INUPM_BACKUP_AT:-03:00} =~ ^([01]?[0-9]|2[0-3]):[0-5][0-9]$ ]] || fail "INUPM_BACKUP_AT is no time such as 03:00"
  [ -f "/usr/share/zoneinfo/$TZ" ] || fail "INUPM_TIMEZONE is no time zone such as Asia/Jakarta"
  for name in INUPM_BACKUP_DAYS INUPM_BACKUP_WEEKS INUPM_BACKUP_MONTHS; do
    [[ ${!name:-1} =~ ^[0-9]{1,4}$ ]] || fail "$name is no number"
  done
  inupm-server settings notify || fail "nobody could be told about a failed backup"
}

daily() {
  local at=${INUPM_BACKUP_AT:-03:00} next=0 time slot good
  trap 'exit 0' TERM INT
  while true; do
    if [ -z "${RESTIC_REPOSITORY:-}" ]; then
      say "THERE IS NO BACKUP. If this VPS is lost, everything is lost. Fill in RESTIC_REPOSITORY in .env"
      sleep 1d & wait $!
      continue
    fi
    time=$(date +%s)
    # From noon, because where clocks are changed in spring some hours of the
    # night do not exist.
    slot=$(($(date -d 'today 12:00' +%s) + (10#${at%:*} - 12) * 3600 + 10#${at#*:} * 60))
    [ "$slot" -le "$time" ] || slot=$((slot - 86400))
    good=$(last_good)
    # More than an hour ahead: the clock was set back.
    if [ "${good%% *}" -lt "$slot" ] && { [ "$time" -ge "$next" ] || [ "$next" -gt $((time + 3600)) ]; }; then
      once_a_day
      next=$(($(date +%s) + 3600))
    fi
    sleep 60 & wait $!
  done
}

once_a_day() {
  local name=${INUPM_DOMAIN:-inupm}
  # A process of its own, because bash forgets `set -e` inside a condition.
  if "$0" now; then
    if [ "${TOLD:-$(recall told)}" != 0 ]; then
      rm -f "$STATE/told"
      TOLD=0
      tell "inupm: backups of $name work again" "The last one is good." || true
    fi
    if is_past "$(recall checked)" 604800 && ! "$0" check; then
      tell "inupm: the stored backups of $name may be DAMAGED" "The weekly check failed: $(recall reason "the log says why").

Look with ./inupm logs backup. docs/INSTALL.md says what to do." || true
    fi
  elif is_past "${TOLD:-$(recall told)}" 82800; then
    # Told only counts if the mail went out: otherwise the next hour tries again.
    if tell "inupm: NO BACKUP of $name" "The backup failed: $(recall reason "the log says why").

It is tried again every hour. Until it works, everything since the last good backup would be lost with the VPS.
Look with ./inupm status and ./inupm logs backup. docs/INSTALL.md says what to do."; then
      # Also here, because on a full disk it cannot be noted, and a mail an hour
      # is too many.
      TOLD=$(date +%s)
      remember told "$TOLD" || true
    fi
  fi
}

status() {
  local good age
  if [ -z "${RESTIC_REPOSITORY:-}" ]; then
    echo "Backup: NONE. No place is set. If this VPS is lost, everything is lost"
    return
  fi
  good=$(last_good)
  if [ "${good%% *}" = 0 ]; then
    echo "Backup: NONE YET. The first one begins by itself. If this stays, ./inupm logs backup says why"
  else
    age=$((($(date +%s) - ${good%% *}) / 3600))
    echo "Backup: ${good##* }, $(date -d "@${good%% *}" '+%F %H:%M %Z'), $age hours ago$([ "$age" -lt 26 ] || echo ". TOO OLD")"
  fi
  [ ! -e "$STATE/reason" ] || echo "The last try FAILED: $(recall reason "the log says why")"
  [ "$(recall gone)" = 0 ] || echo "Files: $(recall gone) parts are GONE from this VPS. docs/INSTALL.md says what to do"
  [ ! -e "$STATE/turning" ] || echo "A restore was cut off. ./inupm start brings it to its end"
  [ ! -e "$STATE/aside" ] || echo "A restore left the data from before it aside. ./inupm restore done removes it, ./inupm restore undo brings it back"
}

list() {
  reach
  look snapshots --tag good --group-by '' --compact
}

# Whether a backup can be restored here. Prints its ID, and tells about it.
choose() {
  local id=${1:-latest} schema known bytes size free
  take_lock
  settled
  # What a killed one left would count as used below.
  forget_new
  reach
  if [ "$id" = latest ]; then
    id=$(newest) || fail "the backups at this place cannot be listed"
    id=${id%% *}
    [ -n "$id" ] || fail "there is no good backup at this place"
  fi
  schema=$(look dump "$id" "$DUMP/schema") || fail "there is no good backup with the ID $id. ./inupm backups shows all"
  known=$(inupm-server schema)
  [ "$schema" -le "$known" ] ||
    fail "this backup was made by a newer version of inupm (its database is at $schema, this version knows $known). Get the newer version first, then restore"
  bytes=$(look stats "$id" --json | grep -o '"total_size":[0-9]*' | cut -d : -f 2)
  size=$(look dump "$id" "$DUMP/size") || fail "the backup $id cannot be read"
  # The files, the dump, the database that is made from it, and what that notes
  # meanwhile.
  size=$((bytes / 1024 * 21 / 20 + size * 2 + RESERVE_KB))
  free=$(free_kb /files)
  [ "$free" -gt "$size" ] ||
    fail "the disk is too full: the backup needs $((size / 1024)) MiB beside what is there, and $((free / 1024)) MiB are free"
  look snapshots "$id" --compact >&2
  echo "$id"
}

forget_new() {
  rm -rf /files/new /backup/in
  query -d postgres -c 'DROP DATABASE IF EXISTS inupm_new WITH (FORCE)'
  # What a killed `restore done` left.
  [ -e "$STATE/aside" ] || drop
}

# Brings a backup beside the present data, and touches none of that.
fetch() {
  local gone adopted
  take_lock
  settled
  [ ! -e "$STATE/aside" ] || fail "the data from before the last restore is still here"
  reach
  adopted=$(newest) || fail "the backups at this place cannot be listed"
  forget_new
  trap 'forget_new || true' EXIT
  say "Getting the files"
  vault restore "$1:/files/now" --target /files/new --verify || fail "the files of the backup cannot be brought here. The lines above say why"
  chmod 700 /files/new
  say "Getting the database"
  vault restore "$1:$DUMP" --target /backup/in --verify || fail "the dump of the backup cannot be brought here. The lines above say why"
  query -d postgres -c 'CREATE DATABASE inupm_new TEMPLATE template0'
  pg_restore --exit-on-error --single-transaction --no-owner -d inupm_new /backup/in/inupm.dump ||
    fail "the dump of the backup cannot be loaded"
  # Section 5: numbers are given out again, so every application must load anew.
  query -d inupm_new -c "UPDATE server_state SET epoch = decode(replace(gen_random_uuid()::text, '-', ''), 'hex')" -c ANALYZE
  gone=$(missing inupm_new /files/new) || fail "the files could not be compared with the database"
  [ "$gone" = 0 ] || say "WARNING: $gone parts of files are not in this backup. Those files cannot be opened"
  rm -rf /backup/in
  # From now on this VPS is the one that goes on with the backups at this place.
  remember adopted "${adopted%% *}"
  # The files are on the disk before the note that they are.
  sync
  trap - EXIT
  remember turning "new old"
  say "The backup is readable and ready"
}

# A database that does not answer is not one that is missing.
has_database() {
  local count
  count=$(query -d postgres -c "SELECT count(*) FROM pg_database WHERE datname = '$1'") ||
    fail "the database does not answer"
  [ "$count" = 1 ]
}

# Puts what a fetch or an undo prepared in the place of the present data. It can
# be killed anywhere and goes on from there. Only while the server is stopped.
turn() {
  local in out had_files=yes
  if ! query -d postgres -c 'SELECT 1' > /dev/null 2> "$TMPDIR/said"; then
    cat "$TMPDIR/said" >&2
    ! grep -q 'role "inupm" does not exist' "$TMPDIR/said" ||
      fail "the very first start of the database was cut off, so it holds nothing and never will. docs/INSTALL.md says how to begin again"
    fail "the database does not let us in. If the line above names the password, INUPM_DB_PASSWORD in .env was changed. Put the old one back"
  fi
  if [ ! -e "$STATE/turning" ]; then
    forget_new
    return
  fi
  read -r in out < "$STATE/turning"
  say "Changing the data over"
  if has_database "inupm_$in"; then
    # Both names in one transaction.
    if has_database inupm; then
      query -d postgres --single-transaction \
        -c "ALTER DATABASE inupm RENAME TO inupm_$out" -c "ALTER DATABASE inupm_$in RENAME TO inupm"
    else
      query -d postgres -c "ALTER DATABASE inupm_$in RENAME TO inupm"
    fi
  fi
  if [ -e "/files/$in" ]; then
    if [ -e /files/now ] && [ ! -e "/files/$out" ]; then mv /files/now "/files/$out"; fi
    mv "/files/$in" /files/now
  fi
  [ -e "/files/$out" ] || had_files=no
  # A server that never ran left nothing worth keeping, and nobody wants back
  # what an undo took away.
  if [ "$out" = gone ] || [ "$had_files" = no ]; then
    drop
  else
    remember aside "$(date +%s)"
  fi
  rm -f "$STATE/turning"
}

# Whether there is data from before a restore. Says which migrations it has.
aside() {
  settled
  [ -e "$STATE/aside" ] || return 1
  query -d inupm_old -c 'SELECT max(version) FROM _sqlx_migrations'
}

# First the note: half of it is nothing to go back to.
drop() {
  rm -f "$STATE/aside"
  query -d postgres -c 'DROP DATABASE IF EXISTS inupm_old WITH (FORCE)' -c 'DROP DATABASE IF EXISTS inupm_gone WITH (FORCE)'
  rm -rf /files/old /files/gone
}

undo() {
  take_lock
  settled
  [ -e "$STATE/aside" ] || fail "there is nothing from before a restore"
  remember turning "old gone"
  turn
}

mkdir -p "$STATE" "$RESTIC_CACHE_DIR" "$TMPDIR"
case ${1:-} in
  daily | settings | aside | check | status | list | fetch | turn | undo | drop | now | choose) "$@" ;;
  last) last_good | cut -d ' ' -f 2 ;;
  place) [ -z "${RESTIC_REPOSITORY:-}" ] || echo yes ;;
  try) [ -z "${RESTIC_REPOSITORY:-}" ] || reach try ;;
  *) fail "unknown: ${1:-nothing}" ;;
esac
