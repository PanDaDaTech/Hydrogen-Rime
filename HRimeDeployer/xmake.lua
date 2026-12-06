target("WeaselDeployer")
  set_kind("binary")
  add_files("./*.cpp")
  add_rules("add_rcfiles", "use_hrimeconstants", "subcmd")
  -- comdlg32：设置页的文件对话框（备份/恢复/导入导出）用的是 GetOpenFileNameW
  -- 与 GetSaveFileNameW；shell32：选文件夹用 SHBrowseForFolderW，以及
  -- ShellExecuteW 打开目录 / 记事本。msbuild 工程走默认库清单所以不写也能
  -- 过，xmake 这边必须显式链，否则 LNK2001。
  add_links("imm32", "kernel32", "rime", "d2d1", "dwrite", "Shcore", "comdlg32",
            "shell32")
  add_deps("WeaselIPC", "RimeWithWeasel", "WeaselUI")
  add_files("$(projectdir)/PerMonitorHighDPIAware.manifest")
  -- subcmd 规则给的是 /SUBSYSTEM:CONSOLE，那会让安装器 ExecWait、托盘
  -- 「重新部署」、开始菜单快捷方式都先弹一个 cmd 黑框。改成 GUI 子系统并
  -- 保留 mainCRTStartup 入口：代码里的 wmain 照旧，只是不再创建控制台。
  add_ldflags("/DEBUG /OPT:ICF /LARGEADDRESSAWARE /ERRORREPORT:QUEUE",
              "/SUBSYSTEM:WINDOWS /ENTRY:wmainCRTStartup")
  before_build(function(target)
    local target_dir = path.join(target:targetdir(), target:name())
    if not os.exists(target_dir) then
      os.mkdir(target_dir)
    end
    target:set("targetdir", target_dir)
  end)
  after_build(function(target)
    -- The debug symbol file follows the name of the target, so pick it up by
    -- pattern instead of guessing the exact file name.
    local target_dir = target:targetdir()
    local function copy_debug(dest)
      for _, pdb in ipairs(os.files(path.join(target_dir, "*.pdb"))) do
        os.cp(pdb, dest)
      end
    end
    if is_arch("x86") then
      os.cp(path.join(target_dir, "WeaselDeployer.exe"), "$(projectdir)/output/Win32")
      copy_debug("$(projectdir)/output/Win32")
    else
      os.cp(path.join(target_dir, "WeaselDeployer.exe"), "$(projectdir)/output")
      copy_debug("$(projectdir)/output")
    end
  end)
