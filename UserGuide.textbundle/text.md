<div style="float: left;margin-right:10pt;">

![](assets/app_icon_256.png){width=256}

</div>

# ManxMonitor User Guide

**Version 1.3.0**

ManxMonitor is a system monitor for Linux, macOS, and Windows. It shows what your computer is doing right now: CPU, GPU, power, temperature, memory, network and disk use, and the busiest processes, as LED meters and line charts. The CPU/GPU/NPU page graphs every CPU core, GPU engine and neural processing unit (NPU). The Processes page lists every process as a tree you can sort, filter and stop processes from. System Info lists the hardware, network and software of the machine in a tree you can open and close, and the Network page scans your local network and lists every device on it.

---

<div style="clear: left;">

## Table of Contents

- [Getting Started](#getting-started)
- [The Window](#the-window)
- [Summary](#summary)
- [CPU/GPU/NPU](#cpugpunpu)
- [Network](#network)
- [Processes](#processes)
- [Storage](#storage)
- [System Info](#system-info)
- [Colors and Settings](#colors-and-settings)
- [Menu-Bar and System-Tray Icon](#menu-bar-and-system-tray-icon)
- [Menus](#menus)
- [File Locations](#file-locations)
- [Platform Support](#platform-support)
- [Troubleshooting](#troubleshooting)
- [License Key](#license-key)
- [License](#license)

---

## Getting Started

Launch ManxMonitor. It opens on the **Summary** page and starts measuring at once. The meters and charts update every second (you can change this in [Settings](#colors-and-settings)). The charts fill in from the right and keep the last two minutes.

ManxMonitor needs no administrator rights. Everything it shows is read the way an ordinary program can read it.

---

## The Window

The sidebar on the left switches between the pages, in this order: **Summary**, **CPU/GPU/NPU**, **Network**, **Processes**, **Storage** and **System Info**. The page on show is highlighted.

At the bottom of the sidebar, **Settings** opens the Settings dialog and **Colors** opens the list of color schemes.

The line at the bottom of the Summary and CPU/GPU/NPU pages shows the number of processes, how long the computer has been up, the update interval, and a count of updates so far.

ManxMonitor remembers the window's size and position and opens it there next time. If that place is no longer on a screen (a monitor was unplugged, or the screen is smaller), the window opens in the middle of the main screen, made smaller if it doesn't fit.

---

## Summary

![The Summary page](assets/summary.png)

### The LED Meters

The panel at the top left has four meters. Each lights from the bottom up, from its color toward a "hot" color at the top, and shows its value underneath.

| Meter | What it shows |
|-------|---------------|
| **CPU** | Total CPU use, as a share of all cores together |
| **GPU** | How busy the GPU is (the busiest GPU if there are several) |
| **Power** | The whole computer's power draw, in watts, on a 0 to 150 W scale |
| **Temp** | The hottest temperature sensor, on a 0 to 110 °C scale |

A meter that the computer cannot measure stays dark and reads **n/a**. Power is measured on macOS, on Linux and Windows laptops running on battery, and on Windows computers with a power meter; see [Platform Support](#platform-support).

### CPU Overview

The chart shows CPU use (left scale, 0 to 100%, with a grid line every 10%) and temperature (right scale, 0 to 110°) over the last two minutes. The heading shows the current CPU use, and the line below the chart repeats the number of logical processors, CPU use and temperature.

### Top Processes

The busiest processes, most CPU first, with their process ID, name, CPU use and memory. Rows are tinted by how busy they are compared with the busiest. CPU use is a share of the whole machine: a process using one core of eight fully shows 12.5%. Choose 5, 10 or 20 processes in Settings.

### Memory Utilization

The memory in use over the last two minutes, against the total. The meter on the left shows the share in use; below the chart are the memory still available and the swap in use.

### Cards

| Card | What it shows |
|------|---------------|
| **Network** | Data received and sent per second, together and separately. The bar is scaled to the fastest recent rate. |
| **Disk Space** | Space used on the startup disk |
| **Swap** | Swap in use, or **none** if the computer has no swap |
| **Processes** | The number of processes, uptime and number of cores |

---

## CPU/GPU/NPU

![The CPU/GPU/NPU page](assets/performance.png)

The CPU/GPU/NPU page has three sections, each a set of small charts of the last two minutes.

### CPU Cores

One chart per logical CPU core, in rows of charts that are wider than tall (8 cores make 2 rows of 4; 18 make 3 rows of 6). Each shows the core's use, 0 to 100%. On Apple Silicon, the efficiency cores and the performance cores usually show very different loads.

### GPU Engines

| Chart | What it is |
|-------|-----------|
| **GPU Total** | macOS only. How busy the whole GPU is, the same reading as the GPU meter on the Summary page. It includes compute work (machine learning, GPU-accelerated effects and the like) that none of the engine charts below show. |
| **Renderer** | The GPU's 3D shading work |
| **Tiler** | Apple GPUs' geometry stage. Other GPUs have no tiler, so it reads **n/a** on Linux and Windows. |
| **Video Encoder** | The hardware video encoder (for example while exporting or video calling) |
| **Video Decoder** | The hardware video decoder (while playing video) |
| **Media Scaler** | The hardware that scales and converts video frames |

The value at the top right of each chart is the current reading, and the label in the chart's corner is its scale: **100%** for busy time, or a number of watts. When the computer has several engines of one kind (two video encoders, or two GPUs) the chart draws a line for each, in shades of the same color, and the reading lists each value, such as **12% · 0%**.

If the GPU meter is high but every engine chart is low, the GPU is busy with compute work: **GPU Total** shows it, and the engines don't. Other systems report only the engines, so there the GPU meter is the Renderer reading and there is no GPU Total chart.

On macOS the video encoder and decoder show the share of time they were working. The media scaler and the Neural Engine show their power in watts, because macOS counts only their energy. A watt chart scales itself to the recent peak, rounded up to 1, 2 or 5 W. M1 chips have no counters for how busy the video engines are, so there the video encoder and decoder show their power in watts too.

### NPU

One chart per neural processing unit. On Mac this section is called **Neural Engine**. A computer without an NPU shows **No NPU found**.

---

## Network

![The Network page](assets/network.png)

The Network page scans the local network and lists every device that answers.

### Running a Scan

1. Choose the interface to scan from the menu in the toolbar, for example **Wi-Fi (en0) 10.0.1.51**. It lists the active interfaces that have an IPv4 address.
2. **From** and **To** are filled in with that interface's subnet, such as 10.0.1.1 to 10.0.1.254. Change them to scan part of it, or a different range. A scan covers at most 1,024 addresses.
3. Click **▶** (Start Scan), or press **Return** in the From or To field.

The table fills in as the scan goes. First every address is pinged; then the computer's neighbor table gives the MAC and IPv6 addresses; then the devices found are asked for their names. The line at the bottom says what the scan is doing, and **Devices seen** counts the rows. A full /24 network takes about ten seconds.

The trash can (**Clear Results**) empties the table.

### The Columns

| Column | What it shows |
|--------|---------------|
| **IPv4 Address** | The device's address |
| **IPv6 Local** | Its IPv6 link-local address (fe80::…) |
| **MAC Address** | Its hardware address |
| **Hostname** | The best name for it: its Windows (NetBIOS) name, else the name its owner gave it (such as **Bedroom Apple TV**), else its mDNS or DNS name |
| **Ping** | **Green**: replied in under 100 ms. **Yellow**: replied more slowly. **Red**: seen on the network but did not answer ping. |
| **Vendor** | The company the MAC address was assigned to. Phones and computers that use a private (randomized) address have none. |
| **Identification** | What the device is. An NDI video source's name comes first; otherwise a model from mDNS (such as **Apple TV 4K (3rd generation)**), the name a UPnP device gives itself (TVs, routers, speakers), or a printer or HomeKit model |
| **DNS Name** | Its name in the local DNS server |
| **mDNS Name** | Its `.local` name |

Many devices don't announce a name or model, so some cells stay empty.

### Sorting and Arranging the Table

- **Click** a column heading to sort by it, smallest first. **Click again** to sort the other way. A **▲** or **▼** marks the sorted column.
- **Drag** a heading left or right to move its column. A line shows where it will go.
- **Drag the right edge** of a heading to make its column wider or narrower.

Addresses sort by number, ping by time (no reply last), and text ignores upper and lower case. Empty cells always go last. The column order, widths and sort are saved and come back the next time you open ManxMonitor.

### Privacy and Permissions

The scan needs no administrator rights. It pings, reads the computer's own neighbor table, and asks devices for their names, the way file sharing and AirPlay find devices.

On macOS, ManxMonitor needs **Local Network** permission to see other devices' MAC addresses. macOS asks the first time you scan; if you said no, turn ManxMonitor on under **System Settings > Privacy & Security > Local Network**. Without it the MAC Address, IPv6 Local and Vendor columns stay empty, and the page says so at the bottom.

Only scan networks you are allowed to scan.

---

## Processes

![The Processes page](assets/processes.png)

The Processes page lists every process on the computer in two groups:

- **Applications**: the programs you started, the ones with a window (on macOS, the ones with a Dock icon).
- **Background Processes**: everything else, starting from the processes the operating system started first (such as `launchd` on macOS).

Each process lists the processes it started under it, one level further in. A **▸** means a process has child processes; click the arrow to open it (**▾**) and click again to close it. Click a group's heading to open or close the whole group. An application's helper processes stay inside the application, not under Background Processes. The heading counts the processes at the top of the group.

### The Columns

| Column | What it shows |
|--------|---------------|
| **Name** | The process's name, indented by its place in the tree |
| **PID** | Its process ID |
| **Status** | Running, Sleeping, Stopped or Zombie |
| **User** | The account it runs as |
| **CPU** | Its share of the whole computer's CPU (one fully used core of eight is 12.5%) |
| **Memory** | The memory it uses |
| **Threads** | How many threads it has |
| **CPU Time** | The processor time it has used since it started, as minutes:seconds, hours:minutes:seconds, or days |

A **—** means the operating system won't tell: on macOS, the memory, threads and CPU time of processes that belong to another user (such as `root`).

**Click** a heading to sort by it; **click again** to sort the other way. Processes are sorted within each level of the tree. **Drag** a heading left or right to move its column. **Drag the right edge** of a heading to make its column wider or narrower; the edge lights up under the pointer. The order, widths and sort are saved and come back next time.

### Selecting

- **Click** a process to select it.
- **Cmd-click** (macOS) or **Ctrl-click** (Windows and Linux) adds a process to the selection or takes it away.
- **Shift-click** selects every process from the last one clicked to this one.

The line at the bottom shows how many processes there are and how many are selected.

### Filtering

Type in the filter field to show only some processes. Processes above a match stay in view, so you can see where it sits in the tree, and every group opens.

| You type | It shows |
|----------|----------|
| `safari` | Processes whose name or user contains "safari", or whose PID is that number |
| `name: xyz` | Processes whose name contains "xyz" |
| `pid: 12344` | The process with that PID; `pid: 12,13` for several |
| `status: running` | Processes whose status starts with "running" |
| `user: root` | Processes of users whose name contains "root" |

Upper and lower case don't matter, and a value can have spaces (`name: visual studio`). Combine terms to narrow the list: `status: running name: java` shows only running java processes. Clear the field to see everything again.

### Stopping a Process

Select one or more processes and click the **stop sign**. ManxMonitor asks first, naming the processes, because stopping can't be undone. **Stop** asks them to quit (on Windows, they are ended at once); **Cancel** leaves them alone. Unsaved work in a stopped program may be lost.

ManxMonitor won't stop itself or the core of the operating system (`launchd`, `init` or `systemd` at PID 1). It can stop only your own processes unless it runs as an administrator; the line at the bottom says when a process couldn't be stopped, and why.

---

## Storage

![The Storage page](assets/storage.png)

The Storage page shows a card for every volume and mount point: the startup disk first, then other internal disks, removable drives and disk images, and network shares. Each card shows:

- the volume's **name**, then its mount point, kind (**Startup disk**, **Internal**, **External** or **Network**), file system, and **read-only** if it can't be written to;
- the **total size** at the top right;
- a **bar** of the space used, which turns amber when the volume is 85% full and red at 95%;
- the space **used** at the bottom left and **free** at the bottom right.

The cards are updated at the update interval while the page is on show. The line at the bottom gives the number of volumes. On macOS the page lists the volumes Finder shows, not the hidden system volumes. Sizes use binary units (1 TB is 1,024 GB).

---

## System Info

![The System Info page](assets/system_info.png)

The list on the left has three groups: **Hardware**, **Network** and **Software**. In each group the overview comes first and the other sections follow alphabetically. Click a section to show it on the right.

The right side is a tree. Groups have an arrow: **▾** when open, **▸** when closed. Click a group to open or close it. Sections with a lot in them (Applications, Fonts) start with their groups closed, so you see a short list of names first; others start fully open.

Each section is read the first time you choose it, in the background. Most take a fraction of a second; Applications, Fonts and Logs can take several seconds, and the page shows **Loading…** meanwhile. A section is kept until you quit, so choosing it again is instant. **Reload** reads the chosen section again, for example after you plug in a USB device.

If a section can't be read, the page says why. A section with nothing in it says **No information found**.

### Network Overview

**Network Overview** lists the interfaces that are active: up, and with an IPv4 address or an IPv6 address other than link-local. Each interface is a group, named like **Wi-Fi (en0)**, with:

| Item | Meaning |
|------|---------|
| **IPv4 Address** | Its IPv4 address |
| **Subnet Mask** | The mask of its subnet, such as 255.255.255.0 |
| **IPv6 Address(es)** | Its IPv6 addresses; global ones first, link-local ones last and marked **(link-local)** |
| **Router** | The default router reached through it |
| **DNS Servers** | The DNS servers it uses |
| **DHCP Client ID** | The client ID it gives the DHCP server, when one is set |
| **MAC Address** | Its hardware address |
| **Speed** and **Duplex** | The link speed and duplex of a wired connection |
| **MTU** | The largest packet it sends |

An item is left out when the operating system does not report it (Wi-Fi reports no speed, and virtual interfaces have no MAC address).

### Where the Information Comes From

| Platform | Source |
|----------|--------|
| macOS | `system_profiler`, the same as Apple's System Information app |
| Linux | The kernel (`/sys`, `/proc`) and the standard tools `lscpu`, `lsblk`, `lspci` and `ip` |
| Windows | Windows Management (CIM) through PowerShell |

---

## Colors and Settings

### Color Schemes

Click **Colors** at the bottom of the sidebar and choose a scheme: **Neon** (the default), **Ocean**, **Amber**, **Sunset** or **Mono**, or one of the one-color versions of Mono: **Red**, **Orange**, **Yellow**, **Lime**, **Green**, **Teal**, **Cyan**, **Blue**, **Purple**, **Magenta** or **Pink**. The menu lists them in two columns. Each line shows three of its colors. The change shows at once and is remembered.

### Settings

![The Settings dialog](assets/settings_dialog.png)

Open **Settings…** from the **ManxMonitor** menu, or click the **Settings** button in the sidebar.

| Setting | Choices |
|---------|---------|
| **Theme** | Light or Dark. The change shows at once; **Cancel** undoes it. |
| **Font Size** | System, Small, Medium or Large |
| **Update every** | 1, 2 or 5 seconds |
| **Processes shown** | 5, 10 or 20 in the Summary's process list |
| **Show icon in the menu bar** (system tray on Windows and Linux) | Off by default. See below. |

**Save** keeps the changes; **Cancel** goes back to how things were.

---

## Menu-Bar and System-Tray Icon

Turn on **Show icon in the menu bar** in **Settings** (**Show icon in the system tray** on Windows and Linux) and a small live icon appears. Click it (right-click on Windows and Linux) for a menu:

- **What the icon shows**: CPU History Graph, CPU LED Bar, Individual CPU LED Bars, Memory History Graph, Temperature History Graph, Power History Graph, GPU History Graph or GPU LED Bar. Your choice is remembered. Choices this computer can't measure (for example Power or GPU on some PCs) are not listed.
- **Hide Main Window / Show Main Window**
- **Quit ManxMonitor**

With the icon on, closing the window only hides it; the icon keeps updating. Use the icon's menu to bring the window back or to quit. The icon is redrawn at every update and matches a light or dark menu bar.

On Linux the icon needs a desktop that supports tray icons (KDE, XFCE, Cinnamon, MATE). On GNOME, install the *AppIndicator and KStatusNotifierItem Support* extension first, or the icon won't appear.

---

## Menus

On macOS the menus are in the system menu bar. On Windows and Linux they are at the top of the window.

| Menu | Items |
|------|-------|
| **ManxMonitor** | About ManxMonitor, Settings… (**Cmd+,** on macOS), Quit (**Cmd+Q** on macOS) |
| **File** (macOS) | Close Window (**Cmd+W**) |
| **Edit** | Cut, Copy, Paste, Select All, for the text fields of the Network page and the dialogs |
| **Help** | License Key…, Send Diagnostic Report… |

![About ManxMonitor](assets/about_dialog.png)

### Send Diagnostic Report

If a meter or graph reads **n/a** and you'd like to know why, choose **Help > Send Diagnostic Report…**. ManxMonitor reads the computer for a few seconds and saves a text report in your Downloads folder (`ManxMonitor-Diagnostics-<date>-<time>.txt`). It then opens a new message to support@glowingcat.com in your email program with the report attached. Add which graphs read n/a and what you were doing, then send it. Nothing is sent until you send it.

The report starts with a checklist of every meter and graph, with **[x]** next to each one that reads n/a. It goes on to the operating system, processor, memory, GPUs and their drivers, NPUs, temperature sensors, batteries and power meters, and what each source ManxMonitor reads answered. It holds no serial numbers, network addresses, computer name or user name. Click **Show Report** to see the file before you send it.

If ManxMonitor can't attach the report itself, it opens a message without the attachment and shows the file, so you can attach it:

- **macOS:** the default email program attaches the report.
- **Windows:** the report is attached by programs that support Simple MAPI, such as classic Outlook and Thunderbird. The new Outlook and the Mail app don't; for those, attach the file yourself.
- **Linux:** the report is attached for Thunderbird (and Betterbird), Evolution, KMail and Claws Mail.

---

## File Locations

| File | Location | Purpose |
|------|----------|---------|
| Settings | `~/.config/glowingcat/manxmonitor-settings.json` (Windows: `.config\glowingcat\manxmonitor-settings.json` in your user folder) | Theme, font size, color scheme, update interval, process count, the column order, widths and sort of the Processes and Network tables, the window's size and position, and the saved license |

Deleting the settings file resets all settings, including the saved license.

---

## Platform Support

| Platform | Status |
|----------|--------|
| macOS (Apple Silicon ARM64) | Full support |
| Windows (x64 and ARM64) | Supported; Power on battery or with a power meter; no Tiler graph |
| Linux (x64 and ARM64) | Supported; Power on battery only; Tiler graph on some Arm GPUs |

ManxMonitor is built with Rust and Slint. Intel Macs can run the ARM64 build under Rosetta 2.

### Platform-Specific Notes

**macOS:**
- GPU use comes from the GPU driver; Power from the battery controller on laptops, and from the System Management Controller on desktops.
- The video engine and Neural Engine graphs use a part of macOS that Apple does not document. If an update removes it, those graphs read **n/a**.
- Running two system monitors at once can make both show lower GPU numbers, because the GPU driver measures use since the last time anyone asked.

**Linux:**
- Intel, AMD, Arm Mali (panthor and panfrost drivers), Qualcomm Adreno and Raspberry Pi GPU engines are measured from the GPU use of your own programs, so GPU work by other users is not counted. NVIDIA GPUs are read through the NVIDIA driver (NVML) when it is installed.
- Arm Mali GPUs report their use only while the driver's profiling is switched on; until then the GPU meter and graphs read **n/a**, and the GPU Engines panel shows the command that switches it on. See [Troubleshooting](#troubleshooting).
- Power is the battery's draw while a laptop runs on battery, or a board's own system power meter where it has one (such as Radxa's). Other desktops and boards, and laptops on mains power, read **n/a**.
- Intel NPUs report how busy they are; other NPUs are listed but read **n/a**.
- The DHCP client ID is known only when NetworkManager runs the interface.

**Windows:**
- GPU engines come from the same counters Task Manager uses, so the numbers match its Performance tab.
- NPUs are the devices Windows lists as NPUs (Windows 11 24H2 and later report them most reliably).
- Temperature comes from the ACPI thermal zones, the hottest one shown. Some desktops report a fixed value or none at all.
- Power is the battery's draw while a laptop runs on battery, or the reading of an ACPI power meter where the computer has one. Otherwise it reads **n/a**.

---

## Troubleshooting

| Problem | What to do |
|---------|-----------|
| A meter reads **n/a** | The computer doesn't report that reading. Power is measured on macOS, on Linux and Windows laptops running on battery, and on Windows computers with a power meter; temperature needs a sensor the operating system can read. To find out why, send a diagnostic report (**Help > Send Diagnostic Report…**). |
| The GPU reads **n/a** on a Linux board with an Arm Mali GPU | The panthor and panfrost drivers count GPU use only while profiling is on. Switch it on with `echo 3 \| sudo tee /sys/class/drm/card0/device/profiling` (panfrost: `echo 1`; use the card whose driver is panthor or panfrost). It lasts until the next restart. To keep it on, put the line `w /sys/class/drm/card0/device/profiling - - - - 3` in `/etc/tmpfiles.d/gpu-profiling.conf`. |
| GPU numbers look low or jump to 0 | Close other system monitors (another copy of ManxMonitor, or a menu-bar monitor) that read the GPU at the same time. |
| The Network table has no MAC addresses (macOS) | Allow ManxMonitor under **System Settings > Privacy & Security > Local Network**, then scan again. |
| A scan finds few devices | Check that the right interface is chosen and that From and To cover your network. Some devices don't answer ping; they still appear if the computer has talked to them, with a red Ping dot. |
| The scan won't start | The bottom line says why: an address that isn't valid, a To address before the From address, or more than 1,024 addresses. |
| A process won't stop | It belongs to another user or to the system, or it ignores the request to quit. Quit it from its own window, or stop it as an administrator. |
| Applications and Background Processes look different from Activity Monitor or Task Manager | ManxMonitor counts a program as an application when it has a window (on macOS, a Dock icon). Programs without one are listed under Background Processes. |
| A System Info section is slow | Applications, Fonts and Logs read a lot; wait for **Loading…** to finish. Later visits are instant until you quit or press **Reload**. |

### Feature Requests and Bug Reporting

You may report issues and request new features using our [GitHub issue tracker](https://github.com/richlesh/ManxMonitor/issues).

---

## License Key

ManxMonitor is free and open source software (GNU General Public License v3.0). A license key is optional. It supports the continued development of the software, and entering one removes the registration reminder: the splash screen shown each time you start the app, and after every 10th change of page, while it is unlicensed. It closes after 20 seconds, or click **OK**.

### How to Obtain a License Key

1. Open the purchase page in your web browser. You can reach it from the **License Key** dialog (click the link **Donate at Glowing Cat Software to get a license key.**).
2. Complete the purchase using **the email address you want the key tied to**. The key is generated from that address, so use one you can still find later.
3. Keep the license key you receive and the email address you used. Together they are your license.

The key is **16 characters** (letters and digits), usually written in four groups of four: `XXXX-XXXX-XXXX-XXXX`.

### Entering Your License Key

1. Choose **Help > License Key…**.
2. Type or paste the **email address** you used for the purchase into the first field.
3. Type or paste the **16-character license key** into the second field. You can paste it with or without dashes, in upper or lower case. The dialog adds the dashes and capital letters for you.
4. When the email and key match, the **Save** button becomes active. Click **Save**. The registration reminder is gone from now on, and **About** shows that the app is licensed.

![License Key dialog](assets/license_dialog.png)

Use **Cancel** to close the dialog without saving.

The email address is not case-sensitive and extra spaces before or after it are ignored. Your license key is checked on your own computer, so no internet connection is needed to enter it.

### Where Your License Is Stored

Your email address and license key are saved in the settings file (see [File Locations](#file-locations)). To move a license to another computer, enter the same email and key there. To remove a license from this computer, delete the license entries from the settings file while the app is closed (or delete the settings file, which also resets your other settings).

### Troubleshooting the License Dialog

| Problem | What to do |
|---------|-----------|
| **Save** stays gray | The email and key do not match. Check that the email is exactly the address used for the purchase, and that the key has 16 characters. |
| Pasted key looks different | That is normal: the dialog removes characters that are not letters or digits, makes letters uppercase, and adds a dash after every fourth character. |
| The reminder still appears after saving | Close and reopen the app, then open **About** to confirm it says the app is licensed. Re-enter the email and key if it does not. |
| The license is gone after reinstalling or on a new computer | Settings live in your home folder, not in the app. Enter the same email and key again. |
| You cannot find your key | Search your mailbox for the purchase receipt. If it is not there, contact Glowing Cat Software at [glowingcatsoftware.com](https://glowingcatsoftware.com) or through the [GitHub issue tracker](https://github.com/richlesh/ManxMonitor/issues). |

### Why Support Open Source?

ManxMonitor is released under the GNU General Public License v3.0, which means it is free to use, study, modify, and share. Open source software like this is often maintained by small teams or individuals who rely on community support to keep improving it.

Purchasing a license key, even though the software is free, directly funds:

- **Ongoing development**: new features, platform support, and other enhancements
- **Bug fixes and maintenance**: keeping the app stable across macOS, Windows, and Linux
- **Long-term sustainability**: ensuring the project remains actively maintained

If ManxMonitor is useful to you, considering a license purchase is a meaningful way to help sustain the open source ecosystem.

---

## License

ManxMonitor is © 2026 Glowing Cat Software, released under the GNU General Public License v3.0 or later. The source code is at [github.com/richlesh/ManxMonitor](https://github.com/richlesh/ManxMonitor). It identifies network vendors with the IEEE registry data in the `oui-data` crate (MIT).
