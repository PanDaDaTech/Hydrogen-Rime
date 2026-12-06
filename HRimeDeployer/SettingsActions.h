#pragma once

#include <string>
#include <vector>

// 设置页里的「非样式」动作：用户词典、同步、部署与算法服务。
//
// 这些操作原来分别挂在托盘菜单里，各自起一个 WeaselDeployer 进程。搬进设置页
// 之后它们和对话框同进程，而 rime 已经在运行，所以必须先把算法服务切到维护
// 模式再动用户数据，否则两边同时写用户词典会写坏。统一收在这里，就不用在
// 每个调用点重复加锁和恢复。
namespace settings_actions {

std::vector<std::wstring> ListUserDicts();

// 备份成功时把快照文件名写回 snapshot（用于提示用户备份到哪了）。
bool BackupUserDict(const std::wstring& dict, std::wstring* snapshot);
bool RestoreUserDict(const std::wstring& snapshot);
// 返回导入/导出的词条数，失败返回 -1。
int ExportUserDict(const std::wstring& dict, const std::wstring& path);
int ImportUserDict(const std::wstring& dict, const std::wstring& path);

bool SyncUserData();

// 重新部署：把 workspace 里的 yaml 重新编译成二进制，改完码表或方案后需要。
bool Redeploy();

// 算法服务：HRimeServer.exe 自己带「已运行则先关再起」的逻辑，所以重启直接
// 再拉一次即可；退出则传 /q。
bool RestartService();
bool QuitService();

std::wstring UserDataDir();
std::wstring LogDir();
std::wstring InstallDir();

// 按程序固定输入方案：配置在 weasel.custom.yaml 的 app_schemas/<exe 名>。
// 打开时若还没有这一段，先补一段注释掉的模板，用户可以照着改。
bool OpenAppSchemaConfig();

// 整机备份：整个用户目录（build 缓存除外）——用户词典、词频、各方案的
// custom.yaml、同步目录都在里面，换机器时整体搬过去就能接着用。
// target 返回实际建出来的文件夹，备份按「HRime-Backup-年月日-时分」命名。
bool ExportBackup(const std::wstring& parent_dir, std::wstring* target);
// 还原只做覆盖写入，不删备份里没有的文件：删用户数据这种事不该由一次
// 点击决定。覆盖之前先把当前状态留一份到用户目录下的 _before_restore_*。
bool RestoreBackup(const std::wstring& backup_dir, std::wstring* safety_copy);

}  // namespace settings_actions
