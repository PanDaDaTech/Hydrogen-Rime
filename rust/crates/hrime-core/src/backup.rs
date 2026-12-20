//! 整机备份与还原：整个用户目录（`build` 缓存、旧的留底与旧备份除外）。
//! 对应 C++ `SettingsActions.cpp` 的 `ExportBackup` / `RestoreBackup`。
//!
//! 还原只做覆盖写入，不删备份里没有的文件；覆盖前先把当前状态留一份到
//! 用户目录下的 `_before_restore_<时间>`。

use std::path::{Path, PathBuf};

/// 以 `_before_restore_` 开头的是还原前的留底，不能跟着备份走，也不能在
/// 还原留底时递归抄自己。`build` 是部署缓存，抄过去没意义还占几十 MB。
pub fn skip_for_backup(name: &str) -> bool {
    name.eq_ignore_ascii_case("build")
        || name.starts_with("_before_restore_")
        || name.starts_with("HRime-Backup-")
}

fn copy_tree(from: &Path, to: &Path, count: &mut usize, failed: &mut bool) {
    if let Err(_) = std::fs::create_dir_all(to) {
        *failed = true;
        return;
    }
    let Ok(entries) = std::fs::read_dir(from) else {
        *failed = true;
        return;
    };
    for entry in entries {
        let Ok(entry) = entry else {
            *failed = true;
            continue;
        };
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if skip_for_backup(name_str) {
            continue;
        }
        let src = entry.path();
        let dst = to.join(&name);
        let Ok(file_type) = entry.file_type() else {
            *failed = true;
            continue;
        };
        if file_type.is_dir() {
            copy_tree(&src, &dst, count, failed);
        } else if file_type.is_file() {
            if let Some(parent) = dst.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            match std::fs::copy(&src, &dst) {
                Ok(_) => *count += 1,
                Err(_) => *failed = true,
            }
        }
    }
}

/// 把 `user_dir` 整棵复制到 `parent_dir/HRime-Backup-<stamp>`，返回实际建出来的目录。
pub fn export_backup(user_dir: &Path, parent_dir: &Path, stamp: &str) -> Result<PathBuf, String> {
    if !user_dir.is_dir() {
        return Err("用户目录不存在".to_string());
    }
    let dst = parent_dir.join(format!("HRime-Backup-{stamp}"));
    let mut count = 0usize;
    let mut failed = false;
    copy_tree(user_dir, &dst, &mut count, &mut failed);
    if count == 0 {
        let _ = std::fs::remove_dir_all(&dst);
        return Err("用户目录里没有可备份的文件".to_string());
    }
    if failed {
        return Err(format!(
            "已复制 {count} 个文件，但部分文件失败：{}",
            dst.display()
        ));
    }
    Ok(dst)
}

/// 用 `backup_dir` 覆盖 `user_dir`；返回（还原前留底目录, 覆盖的文件数）。
pub fn restore_backup(
    backup_dir: &Path,
    user_dir: &Path,
    stamp: &str,
) -> Result<(PathBuf, usize), String> {
    if !backup_dir.is_dir() {
        return Err("备份文件夹不存在".to_string());
    }
    let safety = user_dir.join(format!("_before_restore_{stamp}"));
    if user_dir.is_dir() {
        let mut safety_count = 0usize;
        let mut safety_failed = false;
        copy_tree(user_dir, &safety, &mut safety_count, &mut safety_failed);
    }
    let mut restored = 0usize;
    let mut failed = false;
    copy_tree(backup_dir, user_dir, &mut restored, &mut failed);
    if restored == 0 {
        return Err("备份文件夹里没有可还原的文件".to_string());
    }
    if failed {
        return Err(format!(
            "已覆盖 {restored} 个文件，但部分文件失败；还原前数据留在 {}",
            safety.display()
        ));
    }
    Ok((safety, restored))
}

#[cfg(test)]
mod tests {
    use super::{export_backup, restore_backup, skip_for_backup};

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir()
            .join("hrime-core-backup-test")
            .join(tag);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn skip_rules_match_cpp() {
        assert!(skip_for_backup("build"));
        assert!(skip_for_backup("BUILD"));
        assert!(skip_for_backup("_before_restore_20261220-1200"));
        assert!(skip_for_backup("HRime-Backup-20261220-1200"));
        assert!(!skip_for_backup("rime_mint.userdb"));
        assert!(!skip_for_backup("hrime.custom.yaml"));
    }

    #[test]
    fn export_and_restore_round_trip() {
        let root = temp_dir("round");
        let user = root.join("user");
        std::fs::create_dir_all(user.join("rime_mint.userdb")).unwrap();
        std::fs::create_dir_all(user.join("build")).unwrap();
        std::fs::create_dir_all(user.join("_before_restore_old")).unwrap();
        std::fs::write(user.join("rime_mint.userdb").join("CURRENT"), "v1").unwrap();
        std::fs::write(user.join("build").join("cache.bin"), "cache").unwrap();
        std::fs::write(user.join("_before_restore_old").join("x"), "old").unwrap();
        std::fs::write(user.join("hrime.custom.yaml"), "patch:\r\n").unwrap();

        let parent = root.join("backups");
        std::fs::create_dir_all(&parent).unwrap();
        let target = export_backup(&user, &parent, "20261220-1200").unwrap();
        assert!(target.ends_with("HRime-Backup-20261220-1200"));
        assert!(target.join("rime_mint.userdb").join("CURRENT").is_file());
        assert!(target.join("hrime.custom.yaml").is_file());
        assert!(!target.join("build").exists());
        assert!(!target.join("_before_restore_old").exists());

        // 改掉用户数据后还原，应被备份覆盖，并留下 _before_restore_
        std::fs::write(user.join("rime_mint.userdb").join("CURRENT"), "v2").unwrap();
        let (safety, restored) = restore_backup(&target, &user, "20261220-1300").unwrap();
        assert!(restored >= 2);
        assert_eq!(
            std::fs::read_to_string(user.join("rime_mint.userdb").join("CURRENT")).unwrap(),
            "v1"
        );
        assert!(safety.ends_with("_before_restore_20261220-1300"));
        assert!(safety.join("rime_mint.userdb").join("CURRENT").is_file());
        // 还原前的留底不能把留底自己再抄进去
        assert!(!safety.join("_before_restore_old").exists());
        // 备份里没有的新文件不会被删
        std::fs::write(user.join("extra.txt"), "keep").unwrap();
        restore_backup(&target, &user, "20261220-1400").unwrap();
        assert!(user.join("extra.txt").is_file());
    }

    #[test]
    fn restore_rejects_missing_or_empty_backup() {
        let root = temp_dir("empty");
        let user = root.join("user");
        std::fs::create_dir_all(&user).unwrap();
        assert!(restore_backup(&root.join("nope"), &user, "s").is_err());
        let empty = root.join("empty_backup");
        std::fs::create_dir_all(&empty).unwrap();
        assert!(restore_backup(&empty, &user, "s").is_err());
        assert!(export_backup(&root.join("nope"), &root, "s").is_err());
    }
}
