#!/usr/bin/env bash
# Says why a check failed: in the log, in the summary, and as annotations, which are
# the only part that can be read without signing in. Takes the logs of cargo.
set -u

logs=()
for log in "$@"; do [ -f "$log" ] && logs+=("$log"); done
[ ${#logs[@]} -gt 0 ] || exit 0

why=$(cat "${logs[@]}" | tr -d '\r' | awk '
  /^---- .* stdout ----$/ { said = 1 }
  /^failures:$/ || /^test result:/ || /^error: [0-9]+ targets? failed/ { said = 0 }
  # What the compiler and clippy refuse, and how a test program died, up to the empty
  # line behind it.
  /^error(\[|:)/ || /^Caused by:/ { refused = 1 }
  said || refused { print }
  /^$/ { refused = 0 }
')
echo "$why"
{ echo '```'; tail -c 60000 <<< "$why"; echo '```'; } >> "${GITHUB_STEP_SUMMARY:-/dev/null}"

# GitHub shows ten annotations of a step, so more failures than nine share the last one.
awk '
  function tell() {
    if (text == "") return
    gsub(/%/, "%25", text)
    gsub(/\n/, "%0A", text)
    print "::error title=" title "::" substr(text, 1, 3000)
    text = ""
  }
  /^---- .* stdout ----$/ || /^error(\[|:)/ {
    if (++count <= 10) {
      tell()
      title = $1 == "----" ? $2 : "cargo"
      gsub(/[:,%]+/, ".", title)
    }
  }
  /^$/ || /^note: run with/ { next }
  { text = text $0 "\n" }
  END { tell() }
' <<< "$why"
