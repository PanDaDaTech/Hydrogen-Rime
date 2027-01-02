# Trim oh-my-rime data to the bundled schemas and remove unused files.
param(
  [Parameter(Mandatory = $true)][string]$DataDir
)

$enc = New-Object System.Text.UTF8Encoding($false)

function Read-Text([string]$path) {
  return [System.IO.File]::ReadAllText($path, $enc)
}

function Write-Text([string]$path, [string]$text) {
  [System.IO.File]::WriteAllText($path, $text, $enc)
}

# Schemas that survive into the installer.
$schemas = @('rime_mint.schema.yaml', 'wubi86_jidian.schema.yaml')

# Top-level blocks that belong to dropped schemes or dropped reverse lookups.
$blocks = @('wubi98_mint', 'stroke', 'radical_reverse_lookup', 'reverse_lookup',
            'melt_eng', 'cn_en', 'reduce_english_filter', 'lua_translator',
            'lua_filter', 'transcription_cc')

# Dependency entries, segmentors, translators and filters pointing at dropped
# parts. radical_reverse_lookup is the translator that consumed radical_pinyin.
# transcription_cc 为随 s2t OpenCC 表一并移除的简繁转换过滤器。
$dropped = 'radical_pinyin|radical_reverse_lookup|wubi98_mint|stroke|melt_eng|cn_en|transcription_cc'

foreach ($name in $schemas) {
  $schemaPath = Join-Path $DataDir $name
  if (-not (Test-Path -LiteralPath $schemaPath)) {
    Write-Error "missing schema: $schemaPath"
    exit 1
  }
  $text = Read-Text $schemaPath

  # 方案标识沿用 rime_mint 以兼容已有用户配置，显示名换成白霜拼音。
  if ($name -eq 'rime_mint.schema.yaml') {
    $text = $text.Replace('name: 薄荷拼音-全拼输入', 'name: 白霜拼音')
    $text = $text.Replace('Mintimate的薄荷拼音方案。', '白霜拼音词库（rime-frost），方案标识沿用 rime_mint 以兼容旧配置。')
  }

  # Drop whole top-level blocks (definition + its indented body).
  # Keep it line-based: a dotall match would swallow the rest of the file.
  foreach ($block in $blocks) {
    $text = [regex]::Replace($text, "(?m)^$block`:\r?\n(?:[ \t]+[^\r\n]*\r?\n|\r?\n)*", "")
  }

  # Drop the now orphaned comment headers of the removed blocks.
  $text = [regex]::Replace($text, '(?m)^#[^\r\n]*(英文|混输|中英)[^\r\n]*\r?\n', '')
  $text = [regex]::Replace($text, '(?m)^#[^\r\n]*(reduce_english_filter|autocap_filter|候选位词库)[^\r\n]*\r?\n', '')

  # Drop dependency entries and segmentor/translator references.
  $text = [regex]::Replace($text, "(?m)^[ \t]*-[ \t]+($dropped)\b.*\r?\n", '')
  $text = [regex]::Replace($text, "(?m)^[ \t]*-[ \t]+[A-Za-z_]+@($dropped)\b.*\r?\n", '')
  $text = [regex]::Replace($text, '(?m)^[ \t]*-[ \t]+table_translator@(melt_eng|cn_en)\b.*\r?\n', '')

  # 简繁转换功能已裁剪：剥掉 transcription 开关项、绑定快捷键与块头注释，避免留下失效配置。
  $text = [regex]::Replace($text, '(?m)^([ \t]*)-[ \t]+name:[ \t]+transcription[ \t]*\r?\n(?:[^\r\n]*\r?\n)*?(?=^[ \t]*-[ \t]+\S|^\S)', '')
  $text = [regex]::Replace($text, '(?m)^[ \t]*-[ \t]+\{[^\r\n]*toggle:[ \t]*transcription\b[^\r\n]*\}[^\r\n]*\r?\n', '')
  $text = [regex]::Replace($text, '(?m)^#[^\r\n]*简繁切换[^\r\n]*\r?\n', '')

  # 内置 librime 未编译 librime-lua 插件，所有 lua_translator / lua_filter 引用一律剥掉。
  $text = [regex]::Replace($text, '(?m)^[ \t]*-[ \t]+lua_(translator|filter)(?:@\S+)?[^\r\n]*\r?\n', '')

  # Drop recognizer patterns that point at the removed reverse-lookup tags.
  $text = [regex]::Replace($text, '(?m)^[ \t]+(wubi98_mint|stroke|radical_lookup):[ \t]*".*"[ \t]*\r?\n', '')

  # Without the English scheme the uppercase letters in the speller alphabet
  # only produce empty candidate pages; let them pass through to the app.
  $text = [regex]::Replace($text, '(?m)^([ \t]*alphabet:[ \t]*)zyxwvutsrqponmlkjihgfedcbaZYXWVUTSRQPONMLKJIHGFEDCBA[ \t]*\r?\n', '${1}zyxwvutsrqponmlkjihgfedcba' + "`r`n")

  if ($name -eq 'wubi86_jidian.schema.yaml') {
    # 五笔混输：原先的 reverse_lookup_translator@rime_mint 只对单音节拼音有效，
    # 多音节长句会直接没有候选（候选窗在 inline_preedit 下随之消失）。改用
    # script_translator@rime_mint，直接复用白霜拼音的整句切词引擎。
    $text = $text.Replace('- reverse_lookup_translator@rime_mint', '- script_translator@rime_mint')
    $block = [regex]::Match($text, '(?ms)^rime_mint:\r?\n(?:[ \t]+[^\r\n]*\r?\n)*')
    if (-not $block.Success) {
      Write-Error 'missing rime_mint block in wubi86_jidian.schema.yaml'
      exit 1
    }
    $replacement = "rime_mint:`r`n" +
      "  tag: rime_mint`r`n" +
      "  dictionary: rime_mint`r`n" +
      "  prism: rime_mint`r`n" +
      "  enable_user_dict: false`r`n" +
      "  enable_completion: true`r`n" +
      "  enable_sentence: true`r`n" +
      "  enable_word_completion: true`r`n" +
      "  initial_quality: 1.0`r`n" +
      "  spelling_hints: 0`r`n" +
      "  prefix: `"Up`"`r`n" +
      "  tips: 〔拼音〕`r`n"
    $text = $text.Remove($block.Index, $block.Length).Insert($block.Index, $replacement)
  }

  Write-Text $schemaPath $text
  Write-Output "trimmed $name"
}

# ---- default.yaml ---------------------------------------------------------
$defaultPath = Join-Path $DataDir 'default.yaml'
if (Test-Path -LiteralPath $defaultPath) {
  $keep = @('rime_mint', 'wubi86_jidian')
  $lines = (Read-Text $defaultPath) -split '\r?\n'
  $inList = $false
  $out = New-Object System.Collections.Generic.List[string]
  foreach ($line in $lines) {
    if ($line -match '^schema_list:[ \t]*$') {
      $inList = $true
      $out.Add($line)
      continue
    }
    if ($inList) {
      if ($line -match '^[^\s#]') { $inList = $false }
      elseif ($line -match '^[ \t]*-[ \t]*schema:[ \t]*(\S+)') {
        if ($keep -contains $Matches[1]) { $out.Add($line) }
        continue
      }
    }
    $out.Add($line)
  }
  Write-Text $defaultPath ($out -join "`r`n")
  Write-Output "trimmed default.yaml schema_list"
}

# ---- opencc ---------------------------------------------------------------
# 简繁转换已移除（s2t.json / STCharacters / STPhrases 不再分发），只保留 emoji 转换链
# 所需的 4 个文件；日本/港台等其它转换表同样不随安装包分发。
$openccPath = Join-Path $DataDir 'opencc'
if (Test-Path -LiteralPath $openccPath) {
  $keepOpencc = @('emoji.json', 'emoji.txt', 'spoken.txt', 'others.txt')
  Get-ChildItem -LiteralPath $openccPath -File |
    Where-Object { $keepOpencc -notcontains $_.Name } |
    ForEach-Object { Remove-Item -LiteralPath $_.FullName -Force }
  Write-Output 'trimmed opencc files'
}

# ---- unused data files ----------------------------------------------------
$junk = @(
  'ibus_rime.yaml',
  'squirrel.yaml',
  'key_bindings.yaml',
  'punctuation.yaml',
  'rime.lua',
  'dicts/rime_mint.artists.dict.yaml',
  'dicts/rime_mint.famous.dict.yaml',
  'lua/autocap_filter.lua',
  'lua/aux_code_filter.lua',
  'lua/reduce_english_filter.lua',
  'lua/tag_user_dict.lua'
)
foreach ($rel in $junk) {
  Remove-Item -LiteralPath (Join-Path $DataDir $rel) -Force -ErrorAction SilentlyContinue
}
Remove-Item -LiteralPath (Join-Path $DataDir 'lua') -Recurse -Force -ErrorAction SilentlyContinue
Write-Output 'removed unused data files'
# ---- .dict.yaml source comments + ext weight filter -----------------------
# 词库源码里的整行 # 注释和空行不进安装包（librime 编表只读词条行）。
# 保留 YAML 头字段、--- 与 ... 分隔行以及词条行。
# cn_dicts/ext.dict.yaml 只保留权重 >= 50 的词条（过滤约 19 万条超低频词，大幅减小安装包）。
$dictFiles = Get-ChildItem -LiteralPath $DataDir -Recurse -Filter '*.dict.yaml' -File -ErrorAction SilentlyContinue
$dictSaved = 0
foreach ($dictFile in $dictFiles) {
  $isExt = ($dictFile.Name -eq 'ext.dict.yaml') -and ($dictFile.Directory.Name -eq 'cn_dicts')
  $rawText = Read-Text $dictFile.FullName
  $kept = New-Object System.Collections.Generic.List[string]
  $extKept = 0
  foreach ($line in ($rawText -split '\r?\n')) {
    $trimmed = $line.Trim()
    if ($trimmed -eq '' -or $trimmed.StartsWith('#')) { continue }
    if ($isExt -and $trimmed.Contains("`t")) {
      $parts = $trimmed -split "`t"
      $weight = 0
      if (-not [int]::TryParse($parts[$parts.Count - 1].Trim(), [ref]$weight)) { continue }
      if ($weight -lt 50) { continue }
      $extKept++
    }
    $kept.Add($line.TrimEnd("`r"))
  }
  $newText = ($kept -join "`n").TrimEnd("`n") + "`n"
  $dictSaved += ([System.Text.Encoding]::UTF8.GetByteCount($rawText) - [System.Text.Encoding]::UTF8.GetByteCount($newText))
  Write-Text $dictFile.FullName $newText
  if ($isExt) {
    Write-Output "filtered ext.dict.yaml weight >= 50: kept $extKept entries"
  }
}
Write-Output ("stripped .dict.yaml comments/blank lines (saved {0} KiB raw)" -f [math]::Round($dictSaved / 1KB, 1))
