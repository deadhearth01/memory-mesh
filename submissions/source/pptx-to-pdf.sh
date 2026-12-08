#!/bin/bash
# usage: topdf.sh in.pptx out.pdf   (ONLYOFFICE x2t)
set -e
F="$HOME/Library/Application Support/asc.onlyoffice.ONLYOFFICE/data/fonts"
D=${XD:-$(cd "$(dirname "$0")" && pwd)}; mkdir -p "$D/xtmp"
IN=$(cd "$(dirname "$1")" && pwd)/$(basename "$1"); OUT=$(cd "$(dirname "$2")" && pwd)/$(basename "$2")
cat > "$D/params.xml" <<X
<?xml version="1.0" encoding="utf-8"?>
<TaskQueueDataConvert xmlns:xsd="http://www.w3.org/2001/XMLSchema" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
<m_sFileFrom>$IN</m_sFileFrom><m_sFileTo>$OUT</m_sFileTo><m_nFormatTo>513</m_nFormatTo>
<m_sTempDir>$D/xtmp</m_sTempDir><m_sFontDir>$F</m_sFontDir><m_sAllFontsPath>$F/AllFonts.js</m_sAllFontsPath>
<m_bIsNoBase64>false</m_bIsNoBase64>
</TaskQueueDataConvert>
X
/Applications/ONLYOFFICE.app/Contents/Resources/converter/x2t "$D/params.xml"
