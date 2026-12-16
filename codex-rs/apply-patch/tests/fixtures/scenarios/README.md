# 概述
本目录是 apply-patch 规范的端到端测试集合，旨在方便地移植到其他语言或平台。


# 规范
每个测试用例对应一个目录，由输入状态（input/）、补丁操作（patch.txt）和期望的最终状态（expected/）组成。该结构旨在保持测试简单（即一次只测试一个补丁），同时仍提供足够的灵活性来跨文件测试任意给定操作。

下面是一个创建新文件的简单 apply-patch 测试用例示例：

```
001_add/
  input/
    foo.md
  expected/
    foo.md
    bar.md
  patch.txt
```
