<!-- lf-first-run-note v1:发布流水线靠此标记判断 release 正文是否已含本段,请勿删除 -->
## 首次安装提示:被系统拦截是正常现象

本版本安装包**暂未做付费代码签名与公证**:macOS 包为 ad-hoc 签名、未走 Apple 公证;Windows 包没有 Authenticode 证书。首次下载与打开时 macOS Gatekeeper / Windows SmartScreen 的拦截提示不代表文件有问题——软件完全开源、离线运行,构建在 CI 公开可复现;每个安装包都附 `.sig` 签名文件,应用内自动更新安装前会先校验该签名。

**macOS(dmg)**

1. 打开 `.dmg`,把 **LangFixer.app** 拖进「应用程序」文件夹。
2. 首次打开:右键(或按住 Control 点击)→「打开」;或 系统设置 → 隐私与安全性 底部 →「仍要打开」。
3. 若提示「LangFixer 已损坏,无法打开」——是浏览器附加的隔离属性在拦,并非文件损坏:终端执行 `xattr -dr com.apple.quarantine /Applications/LangFixer.app` 后再打开。

**Windows(setup.exe / msi)**

1. 浏览器提示「通常不会下载」时,选择「保留 / 仍要保存」。
2. 运行时蓝色 SmartScreen 栏「Windows 已保护你的电脑」→「更多信息」→「仍要运行」。
3. 公司管控的电脑可能被 IT 策略直接拦截,需走公司的软件白名单流程。

**Linux(AppImage)**:先 `chmod +x`,再直接运行;无需任何签名放行。

图文版见官网:中文 https://langfixer.jiulu.ltd/#install-help · English https://langfixer.jiulu.ltd/en.html#install-help
