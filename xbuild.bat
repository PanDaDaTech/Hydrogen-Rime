@echo off
setlocal enabledelayedexpansion
if not defined include (
  echo You should run this inside Developer Command Promt!
  exit /b
)
for %%a in ("%include:;=" "%") do (
  echo %%a| findstr /r "ATLMFC\\include" > nul
  if not errorlevel 1 (
    set "atl_lib_dir=%%a"
    set dpi_manifest=!atl_lib_dir:ATLMFC\include=Include\Manifest\PerMonitorHighDPIAware.manifest!
    if not exist ".\PerMonitorHighDPIAware.manifest" (
      copy ""!dpi_manifest!"" .\
    )
  )
)
rem ---------------------------------------------------------------------------
if not exist env.bat copy env.bat.template env.bat
if exist env.bat call env.bat
set PRODUCT_VERSION=
if not defined HRIME_ROOT set HRIME_ROOT=%CD%
if not defined VERSION_MAJOR set VERSION_MAJOR=0
if not defined VERSION_MINOR set VERSION_MINOR=17
if not defined VERSION_PATCH set VERSION_PATCH=4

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
echo BOOST_ROOT=%BOOST_ROOT%

if defined GITHUB_ENV (
	setlocal enabledelayedexpansion
	echo git_ref_name=%PRODUCT_VERSION%>>!GITHUB_ENV!
)

rem ---------------------------------------------------------------------------
rem parse the command line options
set build_config=release
set build_rebuild=0
set build_boost=0
set boost_build_variant=release
set build_data=0
set build_opencc=0
set build_rime=0
set rime_build_variant=release
set build_hrime=0
set build_installer=0
set build_arm64=0
set build_clean=0
set build_commands=0
:parse_cmdline_options
  if "%1" == "" goto end_parsing_cmdline_options
  if "%1" == "debug" (
    set build_config=debug
    set boost_build_variant=debug
    set rime_build_variant=debug
  )
  if "%1" == "release" (
    set build_config=release
    set boost_build_variant=release
    set rime_build_variant=release
  )
  if "%1" == "rebuild" set build_rebuild=1
  if "%1" == "boost" set build_boost=1
  if "%1" == "data" set build_data=1
  if "%1" == "opencc" set build_opencc=1
  if "%1" == "rime" set build_rime=1
  if "%1" == "librime" set build_rime=1
  if "%1" == "hrime" set build_hrime=1
  if "%1" == "hrime" set build_hrime=1
  if "%1" == "installer" set build_installer=1
  if "%1" == "arm64" set build_arm64=1
  if "%1" == "clean" set build_clean=1
  if "%1" == "commands" set build_commands=1
  if "%1" == "all" (
    set build_boost=1
    set build_data=1
    set build_opencc=1
    set build_rime=1
    set build_hrime=1
    set build_installer=1
    set build_arm64=1
    set build_commands=1
  )
  shift
  goto parse_cmdline_options
:end_parsing_cmdline_options

if %build_hrime% == 0 (
if %build_boost% == 0 (
if %build_data% == 0 (
if %build_opencc% == 0 (
if %build_rime% == 0 (
if %build_commands% == 0 (
  set build_hrime=1
))))))
rem 
rem quit HRimeServer.exe before building
cd /d %HRIME_ROOT%
if exist output\HRimeServer.exe (
  output\HRimeServer.exe /q
)

rem build booost
if %build_boost% == 1 (
  if %build_arm64% == 1 (
    call build.bat boost arm64
  ) else (
    call build.bat boost
  )
  if errorlevel 1 exit /b 1
  cd /d %HRIME_ROOT%
)
if %build_rime% == 1 (
  call build.bat rime
  if errorlevel 1 exit /b 1
  cd /d %HRIME_ROOT%
)
if %build_data% == 1 (
  call build.bat data
  if errorlevel 1 exit /b 1
  cd /d %HRIME_ROOT%
)
if %build_opencc% == 1 (
  call build.bat opencc
  if errorlevel 1 exit /b 1
  cd /d %HRIME_ROOT%
)

if %build_commands% == 1 (
  echo Generating compile_commands.json
  xmake project -k compile_commands -m %build_config%
)

if defined SDKVER set build_sdk_option=--vs_sdkver=%SDKVER% -c
if not defined SDKVER set build_sdk_option=

rem if to clean
if %build_clean% == 1 ( goto clean )
if %build_hrime% == 0 ( goto end )

if %build_arm64% == 1 (
  xmake f -a arm64 -m %build_config% %build_sdk_option%
  if %build_rebuild% == 1 ( xmake clean )
  xmake
  if errorlevel 1 goto error
  xmake f -a arm  -m %build_config% %build_sdk_option%
  if %build_rebuild% == 1 ( xmake clean )
  xmake
  if errorlevel 1 goto error
)
xmake f -a x64 -m %build_config% %build_sdk_option%
if %build_rebuild% == 1 ( xmake clean )
xmake
if errorlevel 1 goto error
rem x86 在 x64-only 的 CI 跑里跳过，和 build.bat 的行为对齐（省一半时间）。
rem 但安装器本体 HRimeSetup 只在 x86 配置里定义（xmake.lua 里
rem if is_arch("x86")），所以要出安装包就得单独补编这一个目标。
if not defined HRIME_X64_ONLY (
  xmake f -a x86 -m %build_config% %build_sdk_option%
  if %build_rebuild% == 1 ( xmake clean )
  xmake
  if errorlevel 1 goto error
)
if defined HRIME_X64_ONLY if %build_installer% == 1 (
  xmake f -a x86 -m %build_config% %build_sdk_option%
  rem xmake 的第一个位置参数是 task，直接写目标名会被当成 task 报
  rem "invalid task: HRimeSetup"。
  xmake build HRimeSetup
  if errorlevel 1 goto error
  xmake build HRimeTSF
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
  rem 安装包里的 Rust 三件套由 CI 事先放到 output\rust\<arch>\；
  rem 没有就跳过，避免 xmake 变体在本地裸编时直接失败。
  if exist output\rust\x64\HRimeServer.exe (
    call :make_installer x64
    if errorlevel 1 goto error
    if not defined HRIME_X64_ONLY (
      call :make_installer x86
      if errorlevel 1 goto error
      call :make_installer arm64
      if errorlevel 1 goto error
    )
  ) else (
    echo [installer] rust binaries not staged, skip installer
  )
)
goto end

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

rem 补齐 oh-my-rime emoji 转换表，避免 emoji.json not found。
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
  exit /b 0

:clean
  if exist build (
    rmdir /s /q build
    if errorlevel 1 (
      echo error cleaning hrime build
      goto error
    )
    goto end
  )

:error
  echo error building hrime...
  exit /b 1
  
:end
  cd %HRIME_ROOT%

