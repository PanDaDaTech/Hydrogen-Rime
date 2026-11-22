target("WeaselTSF")
  set_kind("shared")
  add_files("./*.cpp", "HRimeTSF.def")
  add_rules("add_rcfiles", "use_hrimeconstants")
  add_deps("WeaselIPC", "WeaselUI")
  add_links("oleaut32")
  add_cxflags("/GL-", {force = true})
  local fname = ''
  if is_arch("x86") then
    fname = "weasel.dll"
  elseif is_arch("x64") then
    fname = "weaselx64.dll"
  elseif is_arch("arm") then
    fname = "weaselARM.dll"
  elseif is_arch("arm64") then
    fname = "weaselARM64.dll"
  end
  set_filename(fname)

  add_files("$(projectdir)/PerMonitorHighDPIAware.manifest")
  add_shflags("/DEBUG /OPT:REF /OPT:ICF")
  before_build(function(target)
    local target_dir = path.join(target:targetdir(), target:name())
    if not os.exists(target_dir) then
      os.mkdir(target_dir)
    end
    target:set("targetdir", target_dir)
  end)

  after_build(function(target)
    -- Copy one file at a time: the target directory only holds this target's
    -- output, and a wildcard copy aborts the whole build when a symbol file is
    -- absent.
    for _, file in ipairs(os.files(path.join(target:targetdir(), "*.dll"))) do
      os.cp(file, "$(projectdir)/output")
    end
    for _, file in ipairs(os.files(path.join(target:targetdir(), "*.pdb"))) do
      os.cp(file, "$(projectdir)/output")
    end
  end)
