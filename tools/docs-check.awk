# Reads every page under docs/, given in one run, and fails if one of them
# breaks a rule its reader pays for: a paragraph or a page too long to follow,
# a link or a picture that leads nowhere, two siblings claiming one place.
#
# usage: awk -v pictures="docs/a.png docs/b.png" -f docs-check.awk docs/*.md ...
#
# A heading's anchor is spelled one way on GitHub and another by whatever
# publishes the page, and the two agree only on a heading of words of letters
# and digits, one space or one hyphen apart: lower case, each space a hyphen.
# So only such a heading may be linked to.

BEGIN {
  longest_paragraph = 120
  longest_page = 5000
  count = split(pictures, each, " ")
  for (number = 1; number <= count; number++) picture[each[number]] = 1
  if (ARGC < 2) exit
  for (number = 1; number < ARGC; number++) {
    if ((getline line < ARGV[number]) <= 0) refuse(ARGV[number], "is empty, or cannot be read")
    close(ARGV[number])
  }
}

function refuse(where, what) {
  print where ": " what
  refused = 1
}

function directory_of(path) {
  sub(/\/[^\/]*$/, "", path)
  return path
}

function resolve(directory, relative,    parts, count, position, kept, depth, path) {
  count = split(directory "/" relative, parts, "/")
  depth = 0
  for (position = 1; position <= count; position++) {
    if (parts[position] == "" || parts[position] == ".") continue
    if (parts[position] == "..") {
      if (depth == 0) return ""
      depth--
      continue
    }
    kept[++depth] = parts[position]
  }
  path = kept[1]
  for (position = 2; position <= depth; position++) path = path "/" kept[position]
  return path
}

function slug_of(heading) {
  sub(/^#+ +/, "", heading)
  sub(/ +$/, "", heading)
  heading = tolower(heading)
  gsub(/ /, "-", heading)
  return heading
}

function opening_bracket(text, closing,    position, depth, character) {
  depth = 0
  for (position = closing; position >= 1; position--) {
    character = substr(text, position, 1)
    if (character == "]") depth++
    else if (character == "[" && --depth == 0) return position
  }
  return 0
}

function take_target(target, is_picture, alternative,    path, anchor, cut) {
  if (target ~ /^[a-z]+:/) return
  anchor = ""
  path = target
  cut = index(target, "#")
  if (cut > 0) {
    path = substr(target, 1, cut - 1)
    anchor = substr(target, cut + 1)
  }
  path = (path == "") ? FILENAME : resolve(directory_of(FILENAME), path)
  if (path !~ /^docs\//) {
    refuse(FILENAME ":" FNR, "(" target ") leaves docs/, where no reader of the published page can follow; another repository is a URL")
    return
  }
  if (path !~ /\.[a-z0-9]+$/) {
    refuse(FILENAME ":" FNR, "(" target ") names no file; a link names the markdown file it points at")
    return
  }
  if (is_picture) {
    if (alternative == "") refuse(FILENAME ":" FNR, "the picture " target " has no text to stand for it")
    if (path !~ /\.(png|svg)$/) refuse(FILENAME ":" FNR, "the picture " target " is neither a PNG nor an SVG, the two kinds make figures makes")
    cited[path] = 1
  }
  links++
  link_where[links] = FILENAME ":" FNR
  link_path[links] = path
  link_anchor[links] = anchor
  link_target[links] = target
}

function finish_page(    group, name, language, key) {
  if (page == "") return
  if (in_front_matter) refuse(page, "its front matter never closes")
  if (in_fence) refuse(page, "a fence opens and never closes")
  if (page_words > longest_page) {
    refuse(page, page_words " words; a page carries at most " longest_page ", and a longer one is two pages")
  }
  if (title == "") refuse(page, "no title in its front matter")
  if (description == "") refuse(page, "no description in its front matter")
  name = page
  sub(/^.*\//, "", name)
  if (name !~ /^[a-z0-9-]+\.[a-z]+\.md$/) {
    refuse(page, "is not named <name>.<language>.md")
    return
  }
  language = name
  sub(/\.md$/, "", language)
  sub(/^.*\./, "", language)
  group = directory_of(page)
  if (name ~ /^index\./) group = (group == "docs") ? "" : directory_of(group)
  else if (group != "docs") opened_by[page] = group "/index." language ".md"
  if (group == "") {
    if (order != "") refuse(page, "carries an order, and where the whole documentation stands is not ours to say")
    return
  }
  if (order == "") {
    refuse(page, "no order in its front matter to place it among its siblings")
    return
  }
  if (order !~ /^(0|[1-9][0-9]*)$/) {
    refuse(page, "order " order " is not a whole number written plainly")
    return
  }
  key = group SUBSEP language SUBSEP order
  if (key in claimed) refuse(page, "claims order " order ", which " claimed[key] " has")
  claimed[key] = page
}

FNR == 1 {
  finish_page()
  page = FILENAME
  pages[page] = 1
  page_words = 0
  title = description = order = ""
  in_front_matter = ($0 == "---")
  in_fence = 0
  previous_is_text = 0
  if (!in_front_matter) refuse(page, "does not open with front matter")
  next
}

in_front_matter {
  if ($0 == "---") {
    in_front_matter = 0
    next
  }
  if ($0 !~ /^(title|description|order): [^ ]/ || $0 ~ / $/) {
    refuse(FILENAME ":" FNR, "front matter holds a title, a description and an order, each a key, a colon, a space and a value with no blank after it")
    next
  }
  value = $0
  sub(/^[a-z]+: /, "", value)
  if ($0 !~ /^order:/ && (value ~ /^"[^"\\]*"$/ || value ~ /^'[^']*'$/)) {
    value = substr(value, 2, length(value) - 2)
  } else if (value ~ /^[][?:,{}#&*!|>'"%@`-]/) {
    refuse(FILENAME ":" FNR, "a value that begins with a character YAML reads as its own; begin it with a word, or quote it whole")
  } else if (value ~ /:[ \t]|[ \t]#|:$/) {
    refuse(FILENAME ":" FNR, "a colon and a blank, a blank and a #, or a closing colon inside a value, where YAML reads a key or a comment")
  }
  if ($0 ~ /^title:/) title = value
  if ($0 ~ /^description:/) description = value
  if ($0 ~ /^order:/) order = value
  next
}

/^ *```/ && !in_fence && $0 !~ /^```[a-z]*$/ {
  refuse(FILENAME ":" FNR, "a fence opens at the margin with a language's name or nothing after it, or its example goes unchecked")
}

/^ *```/ { in_fence = !in_fence; previous_is_text = 0; next }
in_fence { next }

{ page_words += NF }

/^# / { refuse(FILENAME ":" FNR, "a first-level heading; the title is the front matter's and a page starts at ##") }

/^ ? ? ?\[[^]]+\]: / { refuse(FILENAME ":" FNR, "a link defined apart from its use; write it where it is used, as [text](target)") }

/^##+ / {
  slug = slug_of($0)
  if ((FILENAME, slug) in headings) headings[FILENAME, slug] = "twice"
  else headings[FILENAME, slug] = (slug ~ /^[a-z0-9]+(-[a-z0-9]+)*$/) ? "plain" : "marked"
}

{
  is_item = ($0 ~ /^ *([-*+]|[0-9]+\.) /)
  is_prose = ($0 != "" && !is_item && $0 !~ /^(#|\||>|<|!\[)/)
  if (is_prose && previous_is_text) refuse(FILENAME ":" FNR, "continues the line above; a paragraph is one line, and two paragraphs are a blank line apart")
  previous_is_text = is_prose || is_item
}

$0 !~ /^\|/ && NF > longest_paragraph {
  refuse(FILENAME ":" FNR, "a paragraph of " NF " words; a reader follows at most " longest_paragraph)
}

{
  rest = $0
  gsub(/``([^`]|`[^`])*``/, "``", rest)
  gsub(/`[^`]*`/, "``", rest)
  while (match(rest, /\]\([^)]*\)/)) {
    target = substr(rest, RSTART + 2, RLENGTH - 3)
    sub(/ +"[^"]*"$/, "", target)
    opening = opening_bracket(rest, RSTART)
    take_target(target, opening > 1 && substr(rest, opening - 1, 1) == "!", substr(rest, opening + 1, RSTART - opening - 1))
    rest = substr(rest, RSTART + RLENGTH)
  }
}

END {
  finish_page()
  for (page in opened_by) {
    if (!(opened_by[page] in pages)) refuse(page, "stands in a folder with no " opened_by[page] " to open it")
  }
  for (page in pages) {
    if (page !~ /\/index\.[a-z]+\.md$/) continue
    flat = page
    sub(/\/index\./, ".", flat)
    if (flat in pages) refuse(flat, "and " page " are one page under two names")
  }
  for (number = 1; number <= links; number++) {
    path = link_path[number]
    if (path ~ /\.md$/) found = (path in pages)
    else if (path ~ /\.(png|svg)$/) found = (path in picture)
    else found = 0
    if (!found) {
      refuse(link_where[number], "(" link_target[number] ") names " path ", which is no page or picture here")
      continue
    }
    anchor = link_anchor[number]
    if (anchor == "") continue
    if (!((path, anchor) in headings)) {
      refuse(link_where[number], "(" link_target[number] ") names a heading " path " does not have")
    } else if (headings[path, anchor] == "twice") {
      refuse(link_where[number], "(" link_target[number] ") names a heading " path " has twice, and a link finds only the first")
    } else if (headings[path, anchor] != "plain") {
      refuse(link_where[number], "(" link_target[number] ") names a heading that is more than words of letters and digits one space or hyphen apart, whose published anchor is spelled otherwise; reword the heading")
    }
  }
  for (path in picture) {
    if (!(path in cited)) refuse(path, "is shown by no page")
  }
  if (page == "") refuse("docs/", "no pages were read")
  exit refused
}
