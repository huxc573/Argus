# 增强版

本页介绍 enhance 整合分支包含的功能、开启入口与使用方法，并注明每项功能来源的开发分支。版本名称显示为 `main-DevN`；安装包由本地构建，未带有官方更新签名。

## 空白处右键菜单

**来源分支**：`feat/blank-context-menu`。

在标题栏、标签栏、页面栏、列表周围与状态栏的空白处单击右键，或单击左上角 Argus 图标，打开常用功能菜单。菜单提供运行新任务、查找占用文件的进程、临时打开系统任务管理器、暂停或继续刷新、刷新频率、置顶显示、切换页面、导出当前页为 CSV 与快捷键说明。表格行、表头、图表和输入框保留原有右键操作。详见[界面与操作](README.md)。

![空白处右键菜单](../images/enhance/blank-menu.png)

## 进程页的任务管理器分组

**来源分支**：`feat/task-manager-grouping`。

在**设置 → 语言与外观 → 任务管理器分组**中选择**自动**、**始终分组**或**不分组**。设置作用于进程页的**按应用**与**列表**视图：把进程分为应用、后台进程与 Windows 进程，自动模式只在按名称排序时分组。详见[进程](processes.md)。

![进程页任务管理器分组](../images/enhance/process-groups.png)

## 任务栏监控的逐项外观

**来源分支**：`feat/taskbar-monitor-display`。

组件页的**任务栏监控**支持小任务栏按高度缩放全部五种样式，并可设置字号、文字粗细、不透明度与数值格式。

单击**显示的读数**中每项右侧的 ⋯，可设置该项的名称、数值与单位是否显示、小数位、运行时间格式与标签及数值颜色。颜色可点选预设色块，或单击色块后的彩色圆圈打开取色器；两行读数可分别设置两行的颜色，速率可单击 ⇅ 交换上下顺序。详见[常驻、托盘与快捷键](resident-mode.md)。

![任务栏监控读数](../images/enhance/taskbar-crop.png)
![逐项颜色取色器](../images/enhance/taskbar-picker.png)

## 历史页流量统计

**来源分支**：`feat/traffic-history`。

历史页顶部的切换控件新增**流量统计**，按本地日期汇总上传与下载流量，顶部显示今日、本月与全部已记录天数，可在**列表**与**日历**视图查看。流量由已保存的历史网络速率估算，未运行或暂停记录的时段不计入。详见[历史](history.md)。

![流量统计列表](../images/enhance/history-traffic-list.png)
![流量统计日历](../images/enhance/history-traffic-calendar.png)

## 进程概况停靠右下角

**来源分支**：`feat/vitals-corner`。

在**设置 → 语言与外观 → 进程概况**中把**位置**改为**右下角**，进程概况会以紧凑面板停在进程列表右下角。可在**显示的图表**中增减 CPU、内存、磁盘、网络与 GPU 卡片，也可右键单击面板或单击面板右上角的 ⋯ 菜单切换位置、增减图表或隐藏概况。详见[界面与操作](README.md)。

![进程概况停靠右下角](../images/enhance/vitals-corner.png)
![进程概况设置](../images/enhance/vitals-settings.png)

## WebDAV 云备份

**来源分支**：`feat/webdav-backup`。

在**设置 → 数据与备份 → WebDAV 云备份**中单击**配置 / 打开**，填写服务器地址、用户名、密码、远端目录与设备名。密码使用 Windows DPAPI 加密保存在本机。

可按分类**立即备份**，也可在**从云端还原**中删除远端备份或按分类还原并重新启动。备份内容默认包含设置、规则、界面偏好与流量统计；WebDAV 设置默认不勾选，勾选后密码会以明文写入备份包。配置文件格式升级为 `argusConfig` 2，继续兼容读取 v1。详见[设置](settings.md)。

![WebDAV 云备份配置](../images/enhance/webdav-settings.png)
![按分类还原](../images/enhance/webdav-restore.png)
![WebDAV 备份对话框](../images/enhance/webdav-dialog.png)

## 版本与安装

enhance 分支的构建版本名为 `<主分支版本>+main-DevN`，界面与安装包标题显示 `main-DevN`。安装包未带有官方更新签名，需要手动下载安装；后台自动检查更新在 enhance 构建中关闭，仍可在设置中手动检查更新。版本发布在 [GitHub Releases](https://github.com/huxc573/Argus/releases)。
