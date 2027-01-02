@echo off

setlocal

if not exist env.bat copy env.bat.template env.bat

if exist env.bat call env.bat

rem librime's own build.bat falls back to CMake's default generator, which is
rem still Visual Studio 16 2019. Pin VS2022 unless env.bat already said so.
if not defined CMAKE_GENERATOR set CMAKE_GENERATOR="Visual Studio 17 2022"
if not defined PLATFORM_TOOLSET set PLATFORM_TOOLSET=v143

if not defined HRIME_ROOT set HRIME_ROOT=%CD%

rem librime's build.bat regenerates its env.bat from its own template, which
rem has no CMAKE_GENERATOR; seed it up front so every call site that runs
rem "librime\build.bat deps" uses the same VS2022 generator.
if exist "%HRIME_ROOT%\librime" copy /Y "%HRIME_ROOT%\env.bat" "%HRIME_ROOT%\librime\env.bat" >nul

if not defined VERSION_MAJOR set VERSION_MAJOR=0
if not defined VERSION_MINOR set VERSION_MINOR=18
if not defined VERSION_PATCH set VERSION_PATCH=0

if not defined HRIME_VERSION set HRIME_VERSION=%VERSION_MAJOR%.%VERSION_MINOR%.%VERSION_PATCH%
if not defined HRIME_BUILD set HRIME_BUILD=0

rem use numeric build version for release build
set PRODUCT_VERSION=%HRIME_VERSION%.%HRIME_BUILD%
rem for non-release build, try to use git commit hash as product build version
if not defined RELEASE_BUILD (
  rem check if git is installed and available, then get the short commit id of head
  git --version >nul 2>&1
  if not errorlevel 1 (
    for /f "delims=" %%i in ('git tag --sort=-creatordate ^| findstr /r "%HRIME_VERSION%"') do (
      set LAST_TAG=%%i
      goto found_tag
    )
    :found_tag
    for /f "delims=" %%i in ('git rev-list %LAST_TAG%..HEAD --count') do (
      set HRIME_BUILD=%%i
    )
    rem get short commmit id of head
    for /F %%i in ('git rev-parse --short HEAD') do (set PRODUCT_VERSION=%HRIME_VERSION%.%HRIME_BUILD%.%%i)
  )
)

rem FILE_VERSION is always 4 numbers; same as PRODUCT_VERSION in release build
if not defined FILE_VERSION set FILE_VERSION=%HRIME_VERSION%.%HRIME_BUILD%

echo PRODUCT_VERSION=%PRODUCT_VERSION%
echo HRIME_VERSION=%HRIME_VERSION%
echo HRIME_BUILD=%HRIME_BUILD%
echo HRIME_ROOT=%HRIME_ROOT%
echo HRIME_BUNDLED_RECIPES=%HRIME_BUNDLED_RECIPES%
echo.

if defined GITHUB_ENV (
	setlocal enabledelayedexpansion
	echo git_ref_name=%PRODUCT_VERSION%>>!GITHUB_ENV!
)

if defined BOOST_ROOT (
  if exist "%BOOST_ROOT%\boost" goto boost_found
)
echo Error: Boost not found! Please set BOOST_ROOT in env.bat.
exit /b 1

:boost_found
echo BOOST_ROOT=%BOOST_ROOT%
echo.

if not defined BJAM_TOOLSET (
  rem the number actually means platform toolset, not %VisualStudioVersion%
  set BJAM_TOOLSET=msvc-14.2
)

if not defined PLATFORM_TOOLSET (
  set PLATFORM_TOOLSET=v142
)

if defined DEVTOOLS_PATH set PATH=%DEVTOOLS_PATH%%PATH%

set build_config=Release
set build_option=/t:Build
set build_boost=0
set boost_build_variant=release
set build_data=0
set build_opencc=0
set build_rime=0
set rime_build_variant=release
set build_hrime=0
set build_installer=0
set build_arm64=0

rem parse the command line options
:parse_cmdline_options
  if "%1" == "" goto end_parsing_cmdline_options
  if "%1" == "debug" (
    set build_config=Debug
    set boost_build_variant=debug
    set rime_build_variant=debug
  )
  if "%1" == "release" (
    set build_config=Release
    set boost_build_variant=release
    set rime_build_variant=release
  )
  if "%1" == "rebuild" set build_option=/t:Rebuild
  if "%1" == "boost" set build_boost=1
  if "%1" == "data" set build_data=1
  if "%1" == "opencc" set build_opencc=1
  if "%1" == "rime" set build_rime=1
  if "%1" == "librime" set build_rime=1
  if "%1" == "hrime" set build_hrime=1
  if "%1" == "hrime" set build_hrime=1
  if "%1" == "installer" set build_installer=1
  if "%1" == "arm64" set build_arm64=1
  if "%1" == "all" (
    set build_boost=1
    set build_data=1
    set build_opencc=1
    set build_rime=1
    set build_hrime=1
    set build_installer=1
    set build_arm64=1
  )
  shift
  goto parse_cmdline_options
:end_parsing_cmdline_options

if %build_hrime% == 0 (
if %build_boost% == 0 (
if %build_data% == 0 (
if %build_opencc% == 0 (
if %build_rime% == 0 (
  set build_hrime=1
)))))

rem quit HRimeServer.exe before building
cd /d %HRIME_ROOT%
if exist output\HRimeServer.exe (
  output\HRimeServer.exe /q
)

rem build booost
if %build_boost% == 1 (
  call :build_boost
  if errorlevel 1 exit /b 1
  cd /d %HRIME_ROOT%
)

rem -------------------------------------------------------------------------
rem build librime x64 and Win32
if %build_rime% == 1 (
  rem librime pulls glog/googletest as its own submodules; a plain
  rem "submodules: true" checkout leaves deps/glog empty and CMake fails
  git submodule update --init --recursive
  cd %HRIME_ROOT%\librime
  rem clean cache before building — unless CI restored the build tree from
  rem actions/cache. Deleting it there would throw the cache away and force a
  rem full librime rebuild on every run (measured: 18 of the 26 minutes).
  if not defined HRIME_SKIP_RIME_CLEAN (
    for %%a in ( build dist lib ^
      deps\glog\build ^
      deps\googletest\build ^
      deps\leveldb\build ^
      deps\marisa-trie\build ^
      deps\opencc\build ^
      deps\yaml-cpp\build ) do (
        if exist %%a rd /s /q %%a
    )
  )

  rem build x64 librime
  set ARCH=x64
  call :build_librime_platform x64 %HRIME_ROOT%\lib64 %HRIME_ROOT%\output
  rem build Win32 librime — skipped in x64-only CI runs, which roughly halves
  rem the compile time. Release builds never set HRIME_X64_ONLY.
  if not defined HRIME_X64_ONLY set ARCH=Win32
  if not defined HRIME_X64_ONLY call :build_librime_platform Win32 %HRIME_ROOT%\lib %HRIME_ROOT%\output\Win32
  rem clean the modified file
  rem git checkout .
  rem git submodule foreach git checkout .
)

rem -------------------------------------------------------------------------
if %build_hrime% == 1 (
  if not exist output\data\essay.txt (
    set build_data=1
  )
  if not exist output\data\opencc\emoji.json (
    set build_opencc=1
  )
)
if %build_data% == 1 call :build_data
if %build_opencc% == 1 call :build_opencc_data

if %build_hrime% == 0 goto end

cd /d %HRIME_ROOT%

set HRIME_PROJECT_PROPERTIES=BOOST_ROOT^
  PLATFORM_TOOLSET^
  VERSION_MAJOR^
  VERSION_MINOR^
  VERSION_PATCH^
  PRODUCT_VERSION^
  FILE_VERSION

cscript.exe render.js hrime.props %HRIME_PROJECT_PROPERTIES%

del msbuild*.log

if defined SDKVER set build_sdk_option=/p:WindowsTargetPlatformVersion=%SDKVER%
if not defined SDKVER set build_sdk_option=

if %build_arm64% == 1 (

  msbuild.exe hrime.sln %build_option% /p:Configuration=%build_config% /p:Platform="ARM" /fl6 %build_sdk_option%
  if errorlevel 1 goto error
  msbuild.exe hrime.sln %build_option% /p:Configuration=%build_config% /p:Platform="ARM64" /fl5 %build_sdk_option%
  if errorlevel 1 goto error
)

msbuild.exe hrime.sln %build_option% /p:Configuration=%build_config% /p:Platform="x64" /fl2 %build_sdk_option%
if errorlevel 1 goto error
if not defined HRIME_X64_ONLY (
  msbuild.exe hrime.sln %build_option% /p:Configuration=%build_config% /p:Platform="Win32" /fl1 %build_sdk_option%
  if errorlevel 1 goto error
)
rem x64-only 仍然要出安装包，而安装器本身（HRimeSetup）在 sln 里只映射到
rem Win32，x64 配置下会被跳过。整台 Win32 编一遍要八九分钟，但这个小工程
rem 只依赖 kernel32，单独编十几秒，够 installer 打包用了。
if defined HRIME_X64_ONLY if %build_installer% == 1 (
  rem X64 安装包同时附带 32 位 TSF（hrime.dll -> SysWOW64\hrime.dll），
  rem 只编 TSF 及其静态库依赖（HRimeIPC/HRimeUI），不整编 Win32 方案。
  msbuild.exe HRimeTSF\HRimeTSF.vcxproj %build_option% /p:Configuration=%build_config% /p:Platform="Win32" /p:SolutionDir=%HRIME_ROOT%\ %build_sdk_option%
  if errorlevel 1 goto error
  rem 单独编工程时没有 SolutionDir，而 vcxproj 用 $(SolutionDir)output\ 作
  rem 输出目录，不传就会落到 HRimeSetup\output\ 里去。
  rem TargetName 不传的话 MSBuild 认为产物叫 HRimeSetup.exe（工程名），
  rem 与实际 Link.OutputFile 的 HRimeSetup.exe 不一致，会报 MSB8012。
  msbuild.exe HRimeSetup\HRimeSetup.vcxproj %build_option% /p:Configuration=%build_config% /p:Platform="Win32" /p:SolutionDir=%HRIME_ROOT%\ /p:TargetName=HRimeSetup /fl1 %build_sdk_option%
  if errorlevel 1 goto error
)

if %build_arm64% == 1 (
  pushd arm64x_wrapper
  call build.bat
  if errorlevel 1 goto error
  popd

  copy arm64x_wrapper\hrimeARM64X.dll output
  if errorlevel 1 goto error
)

if %build_installer% == 1 (
  rem 预编译 build 缓存与 data/cn_dicts 源词库重复，单占安装包约 7.5MB（近一半）。
  rem 默认不预编译/不打包，装后首次部署由服务端自动编一次码表；需要预编译缓存时
  rem 可显式设 HRIME_PREBUILT=1 恢复旧行为。
  if /i "%HRIME_PREBUILT%"=="1" call :prebuilt_deploy
  call :make_installer x64
  if errorlevel 1 goto error
  if not defined HRIME_X64_ONLY (
    call :make_installer x86
    if errorlevel 1 goto error
    call :make_installer arm64
    if errorlevel 1 goto error
  )
)

goto end

rem -------------------------------------------------------------------------
rem 预编译码表缓存：首次部署要编全部词库，装完第一次打字要等好几秒。
rem 出包前先拿一版干净的部署跑一遍，把 build 目录一起打进安装包；
rem 装的时候直接落到用户目录，部署器看到缓存比源文件新就跳过编译。
rem 失败不影响出包（拿不到缓存就是回到老样子）。
:prebuilt_deploy
  set "PREBUILT_DIR=%HRIME_ROOT%\output\prebuilt"
  if exist "%PREBUILT_DIR%" rd /s /q "%PREBUILT_DIR%"
  mkdir "%PREBUILT_DIR%" 2>nul
  if not exist "%PREBUILT_DIR%" goto :eof

  rem 部署器从 HKCU 读用户目录，先指到临时目录，跑完再还原。
  set "OLD_USER_DIR="
  reg query "HKCU\Software\Rime\HRime" /v RimeUserDir >nul 2>nul
  if not errorlevel 1 (
    for /f "tokens=3" %%i in ('reg query "HKCU\Software\Rime\HRime" /v RimeUserDir ^| findstr /i RimeUserDir') do set "OLD_USER_DIR=%%i"
  )
  reg add "HKCU\Software\Rime\HRime" /v RimeUserDir /t REG_SZ /d "%PREBUILT_DIR%" /f >nul

  "%HRIME_ROOT%\output\rust\x64\HRimeDeployer.exe" /deploy

  if defined OLD_USER_DIR (
    reg add "HKCU\Software\Rime\HRime" /v RimeUserDir /t REG_SZ /d "%OLD_USER_DIR%" /f >nul
  ) else (
    reg delete "HKCU\Software\Rime\HRime" /v RimeUserDir /f >nul 2>nul
  )

  if exist "%PREBUILT_DIR%\build\" (
    echo [prebuilt] build cache ready
  ) else (
    echo [prebuilt] no build cache, installer falls back to first-run deploy
    rd /s /q "%PREBUILT_DIR%" 2>nul
  )
  goto :eof

rem -------------------------------------------------------------------------
rem 按架构出安装包：install.nsi 用 HRIME_ARCH 决定打包哪套组件
:make_installer
  call :ensure_emoji_opencc
  if errorlevel 1 exit /b 1
  "%ProgramFiles(x86)%"\NSIS\Bin\makensis.exe ^
  /DHRIME_VERSION=%HRIME_VERSION% ^
  /DHRIME_BUILD=%HRIME_BUILD% ^
  /DPRODUCT_VERSION=%PRODUCT_VERSION% ^
  /DHRIME_ARCH=%1 ^
  output\install.nsi
  exit /b %errorlevel%

rem -------------------------------------------------------------------------
rem build boost
:build_boost
  set BJAM_OPTIONS_COMMON=-j%NUMBER_OF_PROCESSORS%^
    --with-filesystem^
    --with-json^
    --with-locale^
    --with-regex^
    --with-serialization^
    --with-system^
    --with-thread^
    define=BOOST_USE_WINAPI_VERSION=0x0603^
    toolset=%BJAM_TOOLSET%^
    link=static^
    runtime-link=static^
    variant=%boost_build_variant%
  
  set BJAM_OPTIONS_X86=%BJAM_OPTIONS_COMMON%^
    architecture=x86^
    address-model=32
  
  set BJAM_OPTIONS_X64=%BJAM_OPTIONS_COMMON%^
    architecture=x86^
    address-model=64
  
  set BJAM_OPTIONS_ARM32=%BJAM_OPTIONS_COMMON%^
    define=BOOST_USE_WINAPI_VERSION=0x0A00^
    architecture=arm^
    address-model=32
  
  set BJAM_OPTIONS_ARM64=%BJAM_OPTIONS_COMMON%^
    define=BOOST_USE_WINAPI_VERSION=0x0A00^
    architecture=arm^
    address-model=64
  
  cd /d %BOOST_ROOT%
  if not exist b2.exe call bootstrap.bat
  if errorlevel 1 goto error
  b2 %BJAM_OPTIONS_X86% stage %BOOST_COMPILED_LIBS%
  if errorlevel 1 goto error
  b2 %BJAM_OPTIONS_X64% stage %BOOST_COMPILED_LIBS%
  if errorlevel 1 goto error
  
  if %build_arm64% == 1 (
    b2 %BJAM_OPTIONS_ARM32% stage %BOOST_COMPILED_LIBS%
    if errorlevel 1 goto error
    b2 %BJAM_OPTIONS_ARM64% stage %BOOST_COMPILED_LIBS%
    if errorlevel 1 goto error
  )
  exit /b

rem ---------------------------------------------------------------------------
:build_data
  copy %HRIME_ROOT%\LICENSE.txt output\
  copy %HRIME_ROOT%\README.md output\README.txt
  set plum_dir=plum
  set rime_dir=output/data
  set WSLENV=plum_dir:rime_dir
  rem oh-my-rime needs its "full" recipe, which also installs dicts/ and lua/
  if not defined HRIME_BUNDLED_RECIPES set HRIME_BUNDLED_RECIPES=prelude Mintimate/oh-my-rime:plum/full
  bash plum/rime-install %HRIME_BUNDLED_RECIPES%
  if errorlevel 1 goto error
  rem the recipe does not always copy the sub-directories; take them from the clone
  set oh_my_rime=%HRIME_ROOT%\plum\package\Mintimate\oh-my-rime
  if exist "%oh_my_rime%\dicts" xcopy /e /i /y /q "%oh_my_rime%\dicts" "output\data\dicts" >nul
  if exist "%oh_my_rime%\lua" xcopy /e /i /y /q "%oh_my_rime%\lua" "output\data\lua" >nul
  rem emoji.json 等四件套只在上游 opencc/ 目录里（不在 librime 预编译 opencc 里），
  rem trim_data.ps1 白名单已保留它们，这里直接拷进 output\data\opencc。
  call :ensure_emoji_opencc
  if errorlevel 1 goto error
  rem 仅打包薄荷拼音与五笔86，其余方案全部移除
  del /q output\data\double_pinyin.schema.yaml output\data\double_pinyin_abc.schema.yaml output\data\double_pinyin_flypy.schema.yaml output\data\double_pinyin_mspy.schema.yaml output\data\double_pinyin_sogou.schema.yaml output\data\double_pinyin_ziguang.schema.yaml 2>nul
  del /q output\data\t9.schema.yaml 2>nul
  del /q output\data\terra_pinyin.schema.yaml output\data\terra_pinyin.dict.yaml output\data\terra_symbols.yaml 2>nul
  del /q output\data\stroke.schema.yaml output\data\stroke.dict.yaml 2>nul
  del /q output\data\radical_pinyin_flypy.schema.yaml 2>nul
  del /q output\data\rime_mint_flypy.schema.yaml 2>nul
  del /q output\data\wubi98_mint.schema.yaml output\data\wubi98_mint.dict.yaml 2>nul
  del /q output\data\radical_pinyin.schema.yaml output\data\radical_pinyin.dict.yaml 2>nul
  del /q output\data\melt_eng.schema.yaml output\data\melt_eng.dict.yaml 2>nul
  del /q output\data\dicts\rime_ice.en.dict.yaml output\data\dicts\rime_ice.en_ext.dict.yaml 2>nul
  del /q output\data\dicts\rime_ice.cn_en*.txt 2>nul
  rem replace the mint pinyin dictionaries with 白霜拼音 (rime-frost) core word
  rem lists: 8105 / 41448 / base / ext / others / corrections（与清风输入法取用一致）
  if exist rime-frost-src rmdir /s /q rime-frost-src
  git clone --depth 1 https://github.com/gaboolic/rime-frost rime-frost-src
  if errorlevel 1 goto error
  if not exist output\data\cn_dicts mkdir output\data\cn_dicts
  del /q output\data\cn_dicts\*.* 2>nul
  for %%f in (8105 41448 base ext others corrections) do copy /y rime-frost-src\cn_dicts\%%f.dict.yaml output\data\cn_dicts\ >nul
  copy /y "%HRIME_ROOT%\resource\rime_mint.dict.yaml" output\data\rime_mint.dict.yaml >nul
  rmdir /s /q rime-frost-src
  rem drop the big mint/wanxiang and unused dictionaries
  del /q output\data\dicts\rime_mint.chars.dict.yaml output\data\dicts\rime_mint.base.dict.yaml output\data\dicts\rime_mint.correlation.dict.yaml output\data\dicts\rime_mint.compatible.dict.yaml output\data\dicts\rime_mint.places.dict.yaml output\data\dicts\rime_mint.ext.dict.yaml 2>nul
  del /q output\data\dicts\other_emoji.dict.yaml output\data\dicts\rime_ice.ext.dict.yaml output\data\dicts\rime_ice.cn_en.txt output\data\dicts\rime_ice.others.dict.yaml 2>nul
  del /q output\data\dicts\wubi98_base.dict.yaml 2>nul
  rem enable wubi <-> pinyin mixed input: let abc_segmentor also tag rime_mint
  if exist output\data\wubi86_jidian.schema.yaml (
    >> output\data\wubi86_jidian.schema.yaml (
      echo.
      echo abc_segmentor:
      echo   extra_tags:
      echo     - rime_mint
    )
  )
  rem 上游 oh-my-rime 自带一份样式配置，文件名还是旧的 weasel.yaml。我们的前端
  rem 只读 hrime.yaml，那份留着没人读、还容易被当成有效配置去改，直接删掉。
  if exist output\data\weasel.yaml del /q output\data\weasel.yaml
  copy /y "%HRIME_ROOT%\resource\hrime.yaml" output\data\hrime.yaml >nul
  rem strip rime_mint's reverse-lookup refs to the schemes we just removed,
  rem and narrow default.yaml's schema_list to what actually ships
  powershell -NoProfile -ExecutionPolicy Bypass -File "%HRIME_ROOT%\resource\trim_data.ps1" -DataDir "%HRIME_ROOT%\output\data"
  if errorlevel 1 goto error
  exit /b

rem ---------------------------------------------------------------------------
:build_opencc_data
  if not exist %HRIME_ROOT%\librime\share\opencc\TSCharacters.ocd2 (
    cd %HRIME_ROOT%\librime
    copy /Y %HRIME_ROOT%\env.bat env.bat >nul
    call build.bat deps %rime_build_variant%
    if errorlevel 1 goto error
  )
  cd %HRIME_ROOT%
  if not exist output\data\opencc mkdir output\data\opencc
  rem 简繁转换已裁剪：不再把 s2t 三件套拷进 output\data\opencc，并清理增量构建残留的旧文件。
  for %%f in (s2t.json STCharacters.ocd2 STPhrases.ocd2) do del /q "output\data\opencc\%%f" 2>nul
  call :ensure_emoji_opencc
  if errorlevel 1 exit /b 1
  exit /b

rem 从 oh-my-rime 克隆目录补齐 emoji.json 转换链所需的 4 个文件，逐个校验存在。
:ensure_emoji_opencc
  if not exist output\data\opencc mkdir output\data\opencc
  set "EMOJI_OC_SRC=%HRIME_ROOT%\plum\package\Mintimate\oh-my-rime\opencc"
  for %%f in (emoji.json emoji.txt spoken.txt others.txt) do (
    if exist "%EMOJI_OC_SRC%\%%f" (
      copy /y "%EMOJI_OC_SRC%\%%f" "output\data\opencc\%%f" >nul
    ) else if not exist "output\data\opencc\%%f" (
      echo missing emoji opencc source: %EMOJI_OC_SRC%\%%f
      exit /b 1
    )
  )
  for %%f in (emoji.json emoji.txt spoken.txt others.txt) do if not exist "output\data\opencc\%%f" (
    echo missing emoji opencc target: output\data\opencc\%%f
    exit /b 1
  )
  exit /b 0

rem ---------------------------------------------------------------------------
rem %1 : ARCH
rem %2 : push | pop , push to backup when pop to restore
:stash_build
  pushd %HRIME_ROOT%\librime
  for %%a in ( build dist lib ^
    deps\glog\build ^
    deps\googletest\build ^
    deps\leveldb\build ^
    deps\marisa-trie\build ^
    deps\opencc\build ^
    deps\yaml-cpp\build ) do (
    if "%2"=="push" (
      if exist %%a  move %%a %%a_%1 
    )
    if "%2"=="pop" (
      if exist %%a_%1  move %%a_%1 %%a 
    )
  )
  popd
  exit /b

rem ---------------------------------------------------------------------------
rem %1 : ARCH
rem %2 : target_path of rime.lib, base %HRIME_ROOT% or abs path
rem %3 : target_path of rime.dll, base %HRIME_ROOT% or abs path
:build_librime_platform
  rem restore backuped %1 build
  call :stash_build %1 pop

  cd %HRIME_ROOT%\librime
  rem librime ships its own env.bat.template; overwrite it so CMAKE_GENERATOR
  rem and PLATFORM_TOOLSET match this hrime checkout
  copy /Y %HRIME_ROOT%\env.bat env.bat >nul
  echo librime generator: %CMAKE_GENERATOR% / toolset %PLATFORM_TOOLSET%
  if not exist lib\opencc.lib (
    call build.bat deps %rime_build_variant%
    if errorlevel 1 (
      call :stash_build %1 push
      goto error
    )
  )
  rem librime installs into %RIME_ROOT%\dist by default; we need one tree per
  rem architecture because the x64 and Win32 builds stash each other's output
  set rime_install_prefix=%HRIME_ROOT%\librime\dist_%1
  call build.bat %rime_build_variant%
  if errorlevel 1 (
    call :stash_build %1 push
    goto error
  )

  cd %HRIME_ROOT%\librime
  call :stash_build %1 push

  rem output\Win32 is only created later by the hrime build, so make the
  rem destination directories exist before copying librime into them
  if not exist %2 mkdir %2
  if not exist %3 mkdir %3

  copy /Y %HRIME_ROOT%\librime\dist_%1\include\rime_*.h %HRIME_ROOT%\include\
  if errorlevel 1 goto error
  copy /Y %HRIME_ROOT%\librime\dist_%1\lib\rime.lib %2\
  if errorlevel 1 goto error
  copy /Y %HRIME_ROOT%\librime\dist_%1\lib\rime.dll %3\
  if errorlevel 1 goto error

  exit /b
rem ---------------------------------------------------------------------------

:error

cd %HRIME_ROOT%
echo error building hrime...
exit /b 1

:end
cd %HRIME_ROOT%
