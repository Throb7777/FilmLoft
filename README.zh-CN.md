# 影阁 FilmLoft

<p align="center">
  <img src="public/app-icon.png" width="96" height="96" alt="影阁 FilmLoft 应用图标">
</p>

<h1 align="center">影阁 FilmLoft</h1>
<p align="center"><strong>FilmLoft</strong></p>
<p align="center">为 Windows 本地电影和剧集打造的沉浸式媒体库。</p>
<p align="center"><strong>当前版本：v0.1.0</strong></p>

<p align="center">
  <a href="README.md">English</a> | 中文
</p>

影阁 FilmLoft 可以把本地视频文件夹整理成一个更接近影视库的浏览体验。它会扫描你的媒体目录，识别电影、剧集、季和集，补全海报、横图、评分、年份、类型、地区和简介，并通过你习惯的外部播放器打开本地文件。

FilmLoft 不是流媒体服务。你的视频文件仍然保留在自己的电脑上。

## FilmLoft 能做什么

FilmLoft 适合本地保存电影、剧集、动画、纪录片或录制视频，并希望用更舒服的方式浏览和播放这些内容的用户。

它可以：

- 扫描一个或多个本地媒体文件夹；
- 识别电影、电视剧、动画、季、集和多版本文件；
- 把相关文件合并成清晰的媒体条目；
- 自动补全海报、横图、评分、年份、类型、国家/地区和简介；
- 把图片缓存到本机，让后续打开更快；
- 优先显示正在观看的内容，把已看完的内容放到后面；
- 通过 PotPlayer、VLC 或自定义播放器路径打开视频；
- 在自动匹配出错时手动选择正确结果或编辑本地资料。

## 主要功能

**本地优先的媒体库**  
FilmLoft 会基于你的文件夹建立本地数据库。它不会移动、重命名或上传你的视频文件。

**自动整理电影和剧集**  
电影和剧集会被整理成可以浏览的条目。剧集可以按季和集展示，同一部电影的多个版本也可以放在一起，而不是分散成多个无关项目。

**元数据和封面补全**  
FilmLoft 可以联网补全影视资料和图片。海报和横图会保存到本地缓存中，第一次匹配完成后，再次打开会更快。

**继续观看**  
正在观看的条目会优先显示。已经看完的内容会自动靠后，让首页更集中在你可能继续播放的内容上。

**手动校正**  
自动匹配很有用，但不可能永远准确。如果某个条目匹配到了错误的电影或剧集，你可以查看候选结果，应用更合适的匹配，缓存其他图片，或直接手动编辑本地资料。

**外部播放器工作流**  
FilmLoft 通过外部 Windows 播放器启动本地视频。推荐使用 PotPlayer，也支持 VLC，并可以在设置中配置自定义播放器路径。

## 下载

前往 [GitHub Releases](../../releases/latest) 下载适合你系统的安装包。

| 文件 | 推荐选择 |
| --- | --- |
| `FilmLoft_0.1.0_windows_x64_setup-YYYYMMDD.exe` | 推荐，大多数现代 64 位 Windows 电脑选择这个版本。 |
| `FilmLoft_0.1.0_windows_x86_setup-YYYYMMDD.exe` | 仅在需要 32 位 Windows 版本时选择。 |
| `FilmLoft_0.1.0_source_YYYYMMDD.zip` | 对应版本的 zip 源码包。 |
| `FilmLoft_0.1.0_source_YYYYMMDD.tar.gz` | 对应版本的 tar.gz 源码包。 |

由于 FilmLoft 目前尚未进行代码签名，Windows 可能会显示 SmartScreen 提示。请只安装本仓库 GitHub Releases 页面提供的文件。

## 快速开始

1. 下载适合你系统的 Windows 安装包。
2. 运行安装器。
3. 在安装过程中选择是否安装支持的播放器，或者选择 **不安装播放器，稍后在软件中配置**。
4. 打开 FilmLoft。
5. 添加一个或多个包含本地视频文件的目录。
6. 等待 FilmLoft 扫描文件并建立本地媒体库。
7. 让元数据、海报和横图在后台补全。
8. 打开一个条目，查看详情并开始播放。

如果媒体库很大，第一次扫描和补全会更久。之后再次打开会复用本地数据库和图片缓存。

## 媒体库排序和展示

FilmLoft 会尽量让首页保持有用，同时减少用户手动整理的负担。

- 正在观看的内容会排在最前面。
- 最近有播放进度的内容会优先展示。
- 已经看完的内容会靠后。
- 已看完内容按名称排序。
- 未观看内容可以出现在正在观看和已看完之间，让每次打开时的媒体库不会完全僵硬。
- 剧集在文件结构足够清楚时会展示季和集。
- 如果一部剧只有单季，FilmLoft 会尽量避免显示多余的季信息。

目标是让关键位置稳定，同时让未观看内容保持一点新鲜感。

## 播放器配置

FilmLoft 不在应用内部捆绑播放器，而是调用你 Windows 系统上的外部播放器。

支持的方式：

- 安装或使用 PotPlayer；
- 安装或使用 VLC；
- 在设置中配置自定义播放器可执行文件路径；
- 安装时跳过播放器，之后再进入软件配置。

如果尚未配置播放器，FilmLoft 仍然可以扫描、整理和补全媒体库，但需要配置播放器后才能直接启动视频文件。

## 元数据和图片

FilmLoft 可以使用内置 metadata proxy 查询资料，因此普通用户不需要自己管理第三方 API key。根据媒体类型和搜索结果，软件可能会使用 TMDB、Bangumi 等元数据来源。

联网匹配可能会发送的信息包括：

- 标题；
- 年份；
- 媒体类型；
- 季和集的提示；
- 从文件夹和文件名推断出的搜索词。

FilmLoft 不会上传你的视频文件。

如果某个条目匹配错误，可以进入详情页查看候选结果，应用正确版本，也可以缓存其他图片或手动编辑本地资料。

## 隐私和本地存储

FilmLoft 的核心设计是本地媒体库。

- 视频文件保留在原始目录中。
- 应用数据库保存在 Windows AppData 中。
- 海报和横图缓存在 Windows AppData 中。
- 元数据查询可能会把搜索词和媒体提示发送给配置的元数据服务。
- FilmLoft 不会上传媒体文件。

卸载 FilmLoft 时，卸载器会移除已安装的应用文件。如果你还想清空数据库和图片缓存，可以另外删除本地 AppData 数据。

## 常见问题

**Windows 提示这是未知应用怎么办？**  
FilmLoft 目前尚未代码签名，所以 SmartScreen 可能会在安装前提示。请确认安装包来自本仓库的 GitHub Releases 页面。

**安装包图标在资源管理器里看起来还是旧的？**  
Windows 资源管理器会缓存同名或相似名称 exe 的图标。FilmLoft 的发布安装包使用带日期的文件名来减少这个问题，但资源管理器有时仍需要刷新缓存。

**点击播放没有反应？**  
进入设置，确认 PotPlayer、VLC 或自定义播放器路径已经正确配置。

**某个条目匹配错了怎么办？**  
进入详情页，查看候选结果并应用正确匹配。也可以手动编辑本地元数据。

**第一次使用时图片加载慢或缺失？**  
图片会在元数据匹配后下载并缓存。媒体库较大或网络较慢时，第一次补全会需要更长时间。

## 从源码运行

需要：

- Windows；
- Node.js 和 npm；
- Rust stable；
- Visual Studio Build Tools with MSVC；
- Tauri 所需依赖。

安装依赖：

```powershell
npm install
```

开发运行：

```powershell
npm run dev
```

构建前端：

```powershell
npm run build
```

构建安装包：

```powershell
npm run build:release:x64
npm run build:release:x86
npm run build:release:all
```

生成源码包：

```powershell
npm run package:source
```

## License

FilmLoft 使用 [MIT License](LICENSE) 发布。
