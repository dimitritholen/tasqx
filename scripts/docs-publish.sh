#!/usr/bin/env bash
#
# Put the guide in the folder GitHub Pages serves.
#
#   scripts/docs-publish.sh <guide.html> <folder> <address>
#
# The guide `tasqx docs` writes is one file that asks no server for anything. A
# chat or a social site that previews a link needs the address of a picture, so
# the tags for it are added here, to the published copy alone (DESIGN.md D335).
set -euo pipefail

if [ "$#" -ne 3 ]; then
    sed -n '3,9p' "$0" | sed 's/^# \{0,1\}//' >&2
    exit 2
fi
guide=$1
folder=$2
address=${3%/}
root=$(cd "$(dirname "$0")/.." && pwd)

title='tasqx documentation'
text='A task manager for you and your coding agent.'
tags="<meta property=\"og:type\" content=\"website\">
<meta property=\"og:title\" content=\"$title\">
<meta property=\"og:description\" content=\"$text\">
<meta property=\"og:url\" content=\"$address/\">
<meta property=\"og:image\" content=\"$address/social-preview.png\">
<meta property=\"og:image:width\" content=\"1200\">
<meta property=\"og:image:height\" content=\"630\">
<meta property=\"og:image:alt\" content=\"The tasqx logo, and the task that tasqx next picks\">
<meta name=\"twitter:card\" content=\"summary_large_image\">"

if [ "$(grep -c '^</head>$' "$guide")" -ne 1 ]; then
    echo "docs-publish.sh: $guide has no single line </head> to put the preview tags before" >&2
    exit 1
fi
mkdir -p "$folder"
TAGS=$tags awk '$0 == "</head>" { print ENVIRON["TAGS"] } { print }' "$guide" >"$folder/index.html"
cp "$root/docs/brand/tasqx-social-preview.png" "$folder/social-preview.png"
# Pages runs Jekyll by default, which would rewrite the file.
touch "$folder/.nojekyll"
