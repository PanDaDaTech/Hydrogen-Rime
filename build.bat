@echo off

setlocal

if not exist env.bat copy env.bat.template env.bat

if exist env.bat call env.bat

rem librime's own build.bat falls back to CMake's default generator, which is
rem still Visual Studio 16 2019. Pin VS2022 unless env.bat already said so.
if not defined CMAKE_GENERATOR set CMAKE_GENERATOR="Visual Studio 17 2022"
if not defined PLATFORM_TOOLSET set PLATFORM_TOOLSET=v143

if not defined WEASEL_ROOT set WEASEL_ROOT=%CD%

rem librime's build.bat regenerates its env.bat from its own template, which
rem has no CMAKE_GENERATOR; seed it up front so every call site that runs
rem "librime\build.bat deps" uses the same VS2022 generator.
if exist "%WEASEL_ROOT%\librime" copy /Y "%WEASEL_ROOT%\env.bat" "%WEASEL_ROOT%\librime\env.bat" >nul

if not defined VERSION_MAJOR set VERSION_MAJOR=0
if not defined VERSION_MINOR set VERSION_MINOR=18
if not defined VERSION_PATCH set VERSION_PATCH=0

if not defined WEASEL_VERSION set WEASEL_VERSION=%VERSION_MAJOR%.%VERSION_MINOR%.%VERSION_PATCH%
if not defined WEASEL_BUILD set WEASEL_BUILD=0

rem use numeric build version for release build
set PRODUCT_VERSION=%WEASEL_VERSION%.%WEASEL_BUILD%
rem for non-release build, try to use git commit hash as product build version
if not defined RELEASE_BUILD (
  rem check if git is installed and available, then get the short commit id of head
  git --version >nul 2>&1
  if not errorlevel 1 (
    for /f "delims=" %%i in ('git tag --sort=-creatordate ^| findstr /r "%WEASEL_VERSION%"') do (
      set LAST_TAG=%%i
      goto found_tag
    )
    :found_tag
    for /f "delims=" %%i in ('git rev-list %LAST_TAG%..HEAD --count') do (
      set WEASEL_BUILD=%%i
    )
    rem get short commmit id of head
    for /F %%i in ('git rev-parse --short HEAD') do (set PRODUCT_VERSION=%WEASEL_VERSION%.%WEASEL_BUILD%.%%i)
  )
)

rem FILE_VERSION is always 4 numbers; same as PRODUCT_VERSION in release build
if not defined FILE_VERSION set FILE_VERSION=%WEASEL_VERSION%.%WEASEL_BUILD%

echo PRODUCT_VERSION=%PRODUCT_VERSION%
echo WEASEL_VERSION=%WEASEL_VERSION%
echo WEASEL_BUILD=%WEASEL_BUILD%
echo WEASEL_ROOT=%WEASEL_ROOT%
echo WEASEL_BUNDLED_RECIPES=%WEASEL_BUNDLED_RECIPES%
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
set build_weasel=0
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
  if "%1" == "weasel" set build_weasel=1
  if "%1" == "installer" set build_installer=1
  if "%1" == "arm64" set build_arm64=1
  if "%1" == "all" (
    set build_boost=1
    set build_data=1
    set build_opencc=1
    set build_rime=1
    set build_weasel=1
    set build_installer=1
    set build_arm64=1
  )
  shift
  goto parse_cmdline_options
:end_parsing_cmdline_options

if %build_weasel% == 0 (
if %build_boost% == 0 (
if %build_data% == 0 (
if %build_opencc% == 0 (
if %build_rime% == 0 (
  set build_weasel=1
)))))

rem quit WeaselServer.exe before building
cd /d %WEASEL_ROOT%
if exist output\weaselserver.exe (
  output\weaselserver.exe /q
)

rem build booost
if %build_boost% == 1 (
  call :build_boost
  if errorlevel 1 exit /b 1
  cd /d %WEASEL_ROOT%
)

rem -------------------------------------------------------------------------
rem build librime x64 and Win32
if %build_rime% == 1 (
  rem librime pulls glog/googletest as its own submodules; a plain
  rem "submodules: true" checkout leaves deps/glog empty and CMake fails
  git submodule update --init --recursive
  cd %WEASEL_ROOT%\librime
  rem clean cache before building
  for %%a in ( build dist lib ^
    deps\glog\build ^
    deps\googletest\build ^
    deps\leveldb\build ^
    deps\marisa-trie\build ^
    deps\opencc\build ^
    deps\yaml-cpp\build ) do (
      if exist %%a rd /s /q %%a
  )

  rem build x64 librime
  set ARCH=x64
  call :build_librime_platform x64 %WEASEL_ROOT%\lib64 %WEASEL_ROOT%\output
  rem build Win32 librime
  set ARCH=Win32
  call :build_librime_platform Win32 %WEASEL_ROOT%\lib %WEASEL_ROOT%\output\Win32
  rem clean the modified file
  rem git checkout .
  rem git submodule foreach git checkout .
)

rem -------------------------------------------------------------------------
if %build_weasel% == 1 (
  if not exist output\data\essay.txt (
    set build_data=1
  )
  if not exist output\data\opencc\TSCharacters.ocd* (
    set build_opencc=1
  )
)
if %build_data% == 1 call :build_data
if %build_opencc% == 1 call :build_opencc_data

if %build_weasel% == 0 goto end

cd /d %WEASEL_ROOT%

set WEASEL_PROJECT_PROPERTIES=BOOST_ROOT^
  PLATFORM_TOOLSET^
  VERSION_MAJOR^
  VERSION_MINOR^
  VERSION_PATCH^
  PRODUCT_VERSION^
  FILE_VERSION

cscript.exe render.js weasel.props %WEASEL_PROJECT_PROPERTIES%

del msbuild*.log

if defined SDKVER set build_sdk_option=/p:WindowsTargetPlatformVersion=%SDKVER%
if not defined SDKVER set build_sdk_option=

if %build_arm64% == 1 (

  msbuild.exe weasel.sln %build_option% /p:Configuration=%build_config% /p:Platform="ARM" /fl6 %build_sdk_option%
  if errorlevel 1 goto error
  msbuild.exe weasel.sln %build_option% /p:Configuration=%build_config% /p:Platform="ARM64" /fl5 %build_sdk_option%
  if errorlevel 1 goto error
)

msbuild.exe weasel.sln %build_option% /p:Configuration=%build_config% /p:Platform="x64" /fl2 %build_sdk_option%
if errorlevel 1 goto error
msbuild.exe weasel.sln %build_option% /p:Configuration=%build_config% /p:Platform="Win32" /fl1 %build_sdk_option%
if errorlevel 1 goto error

if %build_arm64% == 1 (
  pushd arm64x_wrapper
  call build.bat
  if errorlevel 1 goto error
  popd

  copy arm64x_wrapper\weaselARM64X.dll output
  if errorlevel 1 goto error
)

if %build_installer% == 1 (
  "%ProgramFiles(x86)%"\NSIS\Bin\makensis.exe ^
  /DWEASEL_VERSION=%WEASEL_VERSION% ^
  /DWEASEL_BUILD=%WEASEL_BUILD% ^
  /DPRODUCT_VERSION=%PRODUCT_VERSION% ^
  output\install.nsi
  if errorlevel 1 goto error
)

goto end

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
    --build-type=complete
  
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
  copy %WEASEL_ROOT%\LICENSE.txt output\
  copy %WEASEL_ROOT%\README.md output\README.txt
  set plum_dir=plum
  set rime_dir=output/data
  set WSLENV=plum_dir:rime_dir
  rem oh-my-rime needs its "full" recipe, which also installs dicts/ and lua/
  if not defined WEASEL_BUNDLED_RECIPES set WEASEL_BUNDLED_RECIPES=prelude Mintimate/oh-my-rime:plum/full
  bash plum/rime-install %WEASEL_BUNDLED_RECIPES%
  if errorlevel 1 goto error
  rem the recipe does not always copy the sub-directories; take them from the clone
  set oh_my_rime=%WEASEL_ROOT%\plum\package\Mintimate\oh-my-rime
  if exist "%oh_my_rime%\dicts" xcopy /e /i /y /q "%oh_my_rime%\dicts" "output\data\dicts" >nul
  if exist "%oh_my_rime%\lua" xcopy /e /i /y /q "%oh_my_rime%\lua" "output\data\lua" >nul
  if exist "%oh_my_rime%\rime.lua" copy /y "%oh_my_rime%\rime.lua" output\data\rime.lua >nul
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
  rem replace the mint pinyin dictionaries with rime-ice's (smaller) word lists
  if exist rime-ice-src rmdir /s /q rime-ice-src
  git clone --depth 1 https://github.com/iDvel/rime-ice rime-ice-src
  if errorlevel 1 goto error
  if not exist output\data\cn_dicts mkdir output\data\cn_dicts
  copy /y rime-ice-src\cn_dicts\8105.dict.yaml output\data\cn_dicts\ >nul
  copy /y rime-ice-src\cn_dicts\base.dict.yaml output\data\cn_dicts\ >nul
  copy /y rime-ice-src\cn_dicts\others.dict.yaml output\data\cn_dicts\ >nul
  copy /y "%WEASEL_ROOT%\resource\rime_mint.dict.yaml" output\data\rime_mint.dict.yaml >nul
  rmdir /s /q rime-ice-src
  rem drop the big mint/wanxiang and unused dictionaries
  del /q output\data\dicts\rime_mint.chars.dict.yaml output\data\dicts\rime_mint.base.dict.yaml output\data\dicts\rime_mint.correlation.dict.yaml output\data\dicts\rime_mint.compatible.dict.yaml output\data\dicts\rime_mint.places.dict.yaml output\data\dicts\rime_mint.ext.dict.yaml 2>nul
  del /q output\data\dicts\other_emoji.dict.yaml output\data\dicts\rime_ice.ext.dict.yaml output\data\dicts\rime_ice.cn_en.txt 2>nul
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
  rem rime-ice ships its own weasel.yaml; keep ours (single Win11 theme)
  copy /y "%WEASEL_ROOT%\resource\weasel.yaml" output\data\weasel.yaml >nul
  rem strip rime_mint's reverse-lookup refs to the schemes we just removed,
  rem and narrow default.yaml's schema_list to what actually ships
  powershell -NoProfile -ExecutionPolicy Bypass -File "%WEASEL_ROOT%\resource\trim_data.ps1" -DataDir "%WEASEL_ROOT%\output\data"
  if errorlevel 1 goto error
  exit /b

rem ---------------------------------------------------------------------------
:build_opencc_data
  if not exist %WEASEL_ROOT%\librime\share\opencc\TSCharacters.ocd2 (
    cd %WEASEL_ROOT%\librime
    copy /Y %WEASEL_ROOT%\env.bat env.bat >nul
    call build.bat deps %rime_build_variant%
    if errorlevel 1 goto error
  )
  cd %WEASEL_ROOT%
  if not exist output\data\opencc mkdir output\data\opencc
  copy %WEASEL_ROOT%\librime\share\opencc\*.* output\data\opencc\
  if errorlevel 1 goto error
  exit /b

rem ---------------------------------------------------------------------------
rem %1 : ARCH
rem %2 : push | pop , push to backup when pop to restore
:stash_build
  pushd %WEASEL_ROOT%\librime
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
rem %2 : target_path of rime.lib, base %WEASEL_ROOT% or abs path
rem %3 : target_path of rime.dll, base %WEASEL_ROOT% or abs path
:build_librime_platform
  rem restore backuped %1 build
  call :stash_build %1 pop

  cd %WEASEL_ROOT%\librime
  rem librime ships its own env.bat.template; overwrite it so CMAKE_GENERATOR
  rem and PLATFORM_TOOLSET match this weasel checkout
  copy /Y %WEASEL_ROOT%\env.bat env.bat >nul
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
  set rime_install_prefix=%WEASEL_ROOT%\librime\dist_%1
  call build.bat %rime_build_variant%
  if errorlevel 1 (
    call :stash_build %1 push
    goto error
  )

  cd %WEASEL_ROOT%\librime
  call :stash_build %1 push

  rem output\Win32 is only created later by the weasel build, so make the
  rem destination directories exist before copying librime into them
  if not exist %2 mkdir %2
  if not exist %3 mkdir %3

  copy /Y %WEASEL_ROOT%\librime\dist_%1\include\rime_*.h %WEASEL_ROOT%\include\
  if errorlevel 1 goto error
  copy /Y %WEASEL_ROOT%\librime\dist_%1\lib\rime.lib %2\
  if errorlevel 1 goto error
  copy /Y %WEASEL_ROOT%\librime\dist_%1\lib\rime.dll %3\
  if errorlevel 1 goto error

  exit /b
rem ---------------------------------------------------------------------------

:error

cd %WEASEL_ROOT%
echo error building weasel...
exit /b 1

:end
cd %WEASEL_ROOT%
