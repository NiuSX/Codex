Bubblewrap
==========

许多容器运行时工具（如 `systemd-nspawn`、`docker` 等）专注于为系统管理员和编排工具（例如 Kubernetes）提供运行容器的基础设施。

这些工具不适合提供给非特权用户，因为把这类访问变成宿主机上完全特权的 root shell 是轻而易举的。

用户命名空间
---------------

Linux 内核中有一个称为[用户命名空间](https://www.google.com/search?q=user+namespaces+site%3Ahttps%3A%2F%2Flwn.net)的特性，允许非特权用户使用容器特性。Bubblewrap 利用它来构建沙箱，使任何用户都能使用该工具。

从历史上看，并非所有 Linux 发行版都支持（至少默认支持）非特权用户命名空间，因此当二进制文件设置为 setuid root 时，bubblewrap 支持第二种运行模式。在这种配置下，bubblewrap 可以看作是对用户命名空间*子集*的 setuid 实现。然而，bubblewrap 并非所有特性都能在此模式下工作。

不过，setuid 模式已被弃用，因为最近的 Linux 发行版大多支持非特权用户命名空间，而且 setuid 二进制文件带有显著风险。默认情况下，如果 bubblewrap 二进制文件带 setuid 位，它会拒绝工作，必须显式使用 `-Dsupport_setuid=true` 构建才能启用。后续版本的 bubblewrap 计划完全移除这一支持。

最初的 bubblewrap 代码早于用户命名空间出现——它继承自 [xdg-app helper](https://cgit.freedesktop.org/xdg-app/xdg-app/tree/common/xdg-app-helper.c?id=4c3bf179e2e4a2a298cd1db1d045adaf3f564532)，后者又远缘衍生自 [linux-user-chroot](https://git.gnome.org/browse/linux-user-chroot)。

系统安全
---------------

本工具的维护者认为，即使与该发行版上安装的典型软件结合使用，它也不会导致权限提升。不过，它可能会增强已登录用户发起拒绝服务攻击的能力。

特别是，bubblewrap 使用 `PR_SET_NO_NEW_PRIVS` 来关闭 setuid 二进制文件，这是[传统方式](https://en.wikipedia.org/wiki/Chroot#Limitations)来逃离 chroot 之类环境的手段。

沙箱安全
----------------

bubblewrap 是用于构建沙箱环境的工具。bubblewrap 不是具有特定安全策略的完整、现成沙箱。

bubblewrap 的一些用例希望在沙箱与真实系统之间建立安全边界；其他用例则希望改变沙箱内进程的文件系统布局，但并不以安全边界为目标。因此，沙箱进程与宿主机系统之间的保护级别完全取决于传递给 bubblewrap 的参数。

任何为 bubblewrap 构造命令行参数的程序（通常是 Flatpak、libgnome-desktop、sandwine 等更大框架，或临时脚本）都负责定义自己的安全模型，并选择合适的 bubblewrap 命令行参数来实现该安全模型。

需要特别留意的沙箱安全方面在下文[限制](#limitations)一节中描述。

用户
-----

本程序可与所有执行非 root 操作的容器工具共享，例如：

 - [Flatpak](https://www.flatpak.org)
 - [rpm-ostree unprivileged](https://github.com/projectatomic/rpm-ostree/pull/209)
 - [bwrap-oci](https://github.com/projectatomic/bwrap-oci)

我们也希望它能在 Kubernetes/OpenShift 集群中使用。让非特权用户能够使用容器特性，将极大简化交互式调试等场景。

安装
------------

bubblewrap 可在大多数 Linux 发行版的软件包仓库中找到，可以直接安装。

如果需要从源码构建 bubblewrap，可以使用 meson：

```sh
meson _builddir
meson compile -C _builddir
meson test -C _builddir
meson install -C _builddir
```

用法
-----

bubblewrap 的工作方式是创建一个全新的、完全空的挂载命名空间，其根位于一个对宿主机不可见的 tmpfs 上，并会在最后一个进程退出时自动清理。然后你可以使用命令行选项构造根文件系统、进程环境以及要在该命名空间中运行的命令。

源码中有一个更大的[演示脚本](./demos/bubblewrap-shell.sh)，但下面是一个精简版本，它运行一个新的 shell 并复用宿主机的 `/usr`。

```
bwrap \
    --ro-bind /usr /usr \
    --symlink usr/lib64 /lib64 \
    --proc /proc \
    --dev /dev \
    --unshare-pid \
    --new-session \
    bash
```

这是一个不完整的示例，但足以说明问题。更常见的情况是，你不想用宿主机的文件系统树创建容器，而是想针对某个 chroot。这时你可能已经在目标 rootfs 中创建了符号链接 `lib64 -> usr/lib64`，而不是在 tmpfs 中创建。

沙箱化
----------

bubblewrap 的目标是在沙箱中运行应用程序，使其对操作系统的某些部分或用户数据（例如主目录）的访问受到限制。

bubblewrap 总是创建新的挂载命名空间，用户可以精确指定哪些文件系统部分应在沙箱中可见。你指定的任何此类目录默认都以 `nodev` 挂载，并且可以设为只读。

此外，你还可以使用以下内核特性：

用户命名空间（[CLONE_NEWUSER](https://linux.die.net/man/2/clone)）：对沙箱隐藏除当前 uid 和 gid 之外的所有身份。你也可以更改沙箱内 uid/gid 的值。

IPC 命名空间（[CLONE_NEWIPC](https://linux.die.net/man/2/clone)）：沙箱会获得自己的一份所有不同形式 IPC 的副本，例如 SysV 共享内存和信号量。

PID 命名空间（[CLONE_NEWPID](https://linux.die.net/man/2/clone)）：沙箱看不到沙箱之外的任何进程。此外，bubblewrap 会在容器内运行一个极简的 pid1，以满足在沙箱中回收子进程的需求。这避免了如今所称的 [Docker pid 1 问题](https://blog.phusion.nl/docker-and-the-pid-1-zombie-reaping-problem/)。

网络命名空间（[CLONE_NEWNET](https://linux.die.net/man/2/clone)）：沙箱看不到网络。它拥有自己的网络命名空间，其中只有一个 loopback 设备。

UTS 命名空间（[CLONE_NEWUTS](https://linux.die.net/man/2/clone)）：沙箱拥有自己的主机名。

Seccomp 过滤器：你可以传入 seccomp 过滤器，限制沙箱中可执行的系统调用。更多信息参见 [Seccomp](https://en.wikipedia.org/wiki/Seccomp)。

限制
-----------

如上文[沙箱安全](#sandbox-security)一节所述，沙箱进程与宿主机系统之间的保护级别完全取决于传递给 bubblewrap 的参数。以下列出一些需要特别留意的方面。

- 如果你不使用 seccomp 过滤器过滤 `TIOCSTI` 命令，则需要参数 `--new-session` 来防止沙箱外命令执行（参见 [CVE-2017-5226](https://github.com/containers/bubblewrap/issues/142)）。

- 挂载进沙箱的任何内容都可能被用来提升权限。例如，如果你将一个 D-Bus socket 绑定进沙箱，它可能被用来通过 systemd 执行命令。你可以使用 [xdg-dbus-proxy](https://github.com/flatpak/xdg-dbus-proxy) 过滤 D-Bus 通信。

- 某些应用部署了自己的沙箱机制，而这些机制可能受到 bubblewrap 沙箱所施加约束的限制。例如，某些 Web 浏览器通过 seccomp 配置其子进程无法访问文件系统。如果你限制系统调用并且不允许 seccomp 系统调用，浏览器就无法应用这些限制。同样，如果这些规则被编译到一个在沙箱中不可用的文件中，浏览器也无法从该文件加载规则并应用这些限制。

相关项目比较：Firejail
------------------------------------

[Firejail](https://github.com/netblue30/firejail/tree/HEAD/src/firejail) 类似于 bubblewrap 拆分出来之前的 Flatpak，因为它将 setuid 工具与大量桌面特有的沙箱特性结合在一起。例如，Firejail 了解 Pulseaudio，而 bubblewrap 不了解。

bubblewrap 的作者认为，审计一个小型 setuid 程序要容易得多，并且像 Pulseaudio 过滤这样的特性应作为非特权进程保留，正如现在 Flatpak 中的做法。

另外，@cgwalters 认为尝试[白名单文件路径](https://github.com/netblue30/firejail/blob/37a5a3545ef6d8d03dad8bbd888f53e13274c9e5/src/firejail/fs_whitelist.c#L176)是个坏主意，因为用户操纵路径的方式数不胜数，系统管理员配置系统的方式也数不胜数。bubblewrap 的做法是只保留少数特定的 Linux capability（例如 `CAP_SYS_ADMIN`），但始终以调用者的 uid 访问文件系统。这彻底杜绝了 [TOCTTOU 攻击](https://cwe.mitre.org/data/definitions/367.html)之类的问题。

相关项目比较：Sandstorm.io
----------------------------------------

[Sandstorm.io](https://sandstorm.io/) 需要非特权用户命名空间来搭建其沙箱，不过它也很容易改为以 setuid 模式运行。@cgwalters 认为他们的代码相当不错，但统一到 bubblewrap 上仍然可能是有意义的。不过，Sandstorm 的 @kentonv 认为，虽然这在原则上合理，但目前迁移成本超过了实际收益。这个决定将来可以重新评估，但目前没有积极推进。

相关项目比较：runc/binctr
----------------------------------------

[runC](https://github.com/opencontainers/runc) 目前正在致力于支持[无 root 容器](https://github.com/opencontainers/runc/pull/774)，在安装 runC 时不需要 `setuid` 或其他特权（使用非特权用户命名空间而不是 `setuid`），并支持容器的创建和管理。不过，runC 的标准使用方式类似于 [systemd nspawn](https://www.freedesktop.org/software/systemd/man/systemd-nspawn.html)，是供 root 调用的工具。

bubblewrap 的作者认为 runc 和 systemd-nspawn 并非为 setuid 设计，距离支持这种模式还很远。不过借助无 root 容器，runC 将能够满足 bubblewrap 支持的某些用例（同时还有作为标准化且完整的 OCI 运行时的额外好处）。

[binctr](https://github.com/jfrazelle/binctr) 只是 runC 的封装，因此继承了它的所有设计权衡。

名字是怎么回事？！
----------------------

选择 bubblewrap 这个名字是为了传达：该工具作为应用程序的父进程运行（因此从某种意义上说包裹着它），并在其周围创建保护层（沙箱）。

![](bubblewrap.jpg)

（Bubblewrap 猫由 [dancing_stupidity](https://www.flickr.com/photos/27549668@N03/) 提供）
