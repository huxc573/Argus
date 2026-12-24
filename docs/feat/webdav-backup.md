# WebDAV 云备份

**来源分支**：`feat/webdav-backup`。

在**设置 → 数据与备份 → WebDAV 云备份**中单击**配置 / 打开**，填写服务器地址、用户名、密码、远端目录与设备名。密码使用 Windows DPAPI 加密保存在本机。

可按分类**立即备份**，也可在**从云端还原**中删除远端备份或按分类还原并重新启动。备份内容默认包含设置、规则、界面偏好与流量统计；WebDAV 设置默认不勾选，勾选后密码会以明文写入备份包。配置文件格式升级为 `argusConfig` 2，继续兼容读取 v1。

![WebDAV 云备份配置](../../previews/feat/webdav-backup/webdav-settings.png)
![按分类还原](../../previews/feat/webdav-backup/webdav-restore.png)
![WebDAV 备份对话框](../../previews/feat/webdav-backup/webdav-dialog.png)
