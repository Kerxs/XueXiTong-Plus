# 1.3.5 安装包体积

| 文件 | 1.3.4 | 1.3.5 |
| --- | --- | --- |
| Android APK | 29.5 MB | 50.2 MB |
| Windows 安装程序 | 76.6 MB | 76.6 MB |
| Windows 免安装 zip | 89.6 MB | 89.6 MB |

手机多出的约 20.7 MB 是验证码识别（`CaptchaOcr.kt`）：

| 内容 | APK 内（压缩后） |
| --- | --- |
| ONNX Runtime arm64（`libonnxruntime.so` + jni） | 约 13.8 MB |
| 识别模型 `common_old.onnx`（与桌面 ddddocr 同一个文件） | 约 6.8 MB |
| 字符表 `charset.json` | 约 0.02 MB |

试过的取舍：

- 模型原来设为不压缩存放（13.6 MB），改为压缩后省 6.8 MB；读取时整个读进内存，没有区别。
- x86_64 的 ONNX Runtime（压缩后 16.5 MB）不放进发布包：真实手机都是 arm64，x86_64 基本只有模拟器。那里识别不可用（返回空），其余功能正常。调试包保留，用来在模拟器上跑 `CaptchaOcrTest`。
- 没有做 ONNX Runtime 精简构建（只含这个模型用到的算子）：能再省约 10 MB，但要自己编译和维护原生库。
