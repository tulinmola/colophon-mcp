# Reads every page under docs/, given in one run, and fails if a sentence runs
# past what a reader follows at once, or if a page uses a phrase the pages have
# retired. It stands apart from docs-check.awk, the emulator's copied, so that
# file stays as the emulator keeps it.
#
# usage: awk -f docs-words.awk docs/*.md ...
#
# A sentence ends at a full stop, a question mark or an exclamation mark, with
# any closing quote or bracket, followed by a space and anything but a
# lower-case letter, or at the end of its line. Fences are skipped. A retired
# phrase is sought on every other line; sentences are weighed only in prose, so
# front matter, headings, tables, quotations, HTML and pictures are not. A code
# span counts as one word, and a link as its words without its target.

BEGIN {
  longest_sentence = 35
  retired["stood up"] = "opened"
  retired["stand up"] = "open"
  retired["stands up"] = "opens"
  retired["standing up"] = "opening"
  retired["put away"] = "closed, or dropped for a state"
  retired["puts away"] = "closes, or drops for a state"
  retired["putting away"] = "closing, or dropping for a state"
  retired["let go"] = "released for a key, dropped for a state"
  retired["lets go"] = "releases for a key, drops for a state"
  retired["letting go"] = "releasing for a key, dropping for a state"
  # "put the machine away" is the same phrase, so what a phrase acts on may
  # part it: a pronoun; a code span, alone or after an article; or a machine, a
  # key or a state after one.
  acted_on = "( (it|them|(the|a|an|each|every|its) (machines?|keys?|states?|x)|x))?"
  for (phrase in retired) {
    split(phrase, parts, " ")
    parted[phrase] = "[^a-z]" parts[1] acted_on " " parts[2] "[^a-z]"
  }
}

function refuse(where, what) {
  print where ": " what
  refused = 1
}

function weigh(sentence,    words, count, opening) {
  count = split(sentence, words, " ")
  if (count <= longest_sentence) return
  opening = words[1] " " words[2] " " words[3] " " words[4]
  refuse(FILENAME ":" FNR, "a sentence of " count " words, \"" opening " ...\"; a reader follows at most " longest_sentence ", so split it or make it a list")
}

FNR == 1 {
  in_front_matter = ($0 == "---")
  in_fence = 0
  if (in_front_matter) next
}

in_front_matter && $0 == "---" { in_front_matter = 0; next }
!in_front_matter && /^ *```/ { in_fence = !in_fence; next }
in_fence { next }

{
  text = $0
  sub(/^ *([-*+]|[0-9]+\.) /, "", text)
  gsub(/``([^`]|`[^`])*``/, "X", text)
  gsub(/`[^`]*`/, "X", text)
  gsub(/\]\([^)]*\)/, "", text)
  gsub(/[][*]/, "", text)
  lowered = " " tolower(text) " "
  for (phrase in retired) {
    if (lowered ~ parted[phrase]) {
      refuse(FILENAME ":" FNR, "\"" phrase "\", a phrase the pages once used; write " retired[phrase])
    }
  }
}

in_front_matter || /^(#|\||>|<|!\[)/ || $0 == "" { next }

{
  while (match(text, /[.!?]["')]* +[^a-z ]/)) {
    weigh(substr(text, 1, RSTART))
    text = substr(text, RSTART + RLENGTH - 1)
  }
  weigh(text)
}

END { exit refused }
