# Icons

Committed rather than drawn at build time, so a build depends on neither a font
download nor Pillow. Regenerate only when the mark itself changes.

| File | Needed for |
| --- | --- |
| `icon.icns` | macOS: the Dock, the Finder, the About panel |
| `icon.ico` | Windows: the taskbar, Explorer, and the resource compiled into the `.exe` |
| `32x32.png` | the first `.png` in the list, which `tauri::generate_context!` compiles into the binary as the default window icon |
| `128x128.png`, `128x128@2x.png` | the bundler's other sizes |
| `source.png` | the 1024×1024 drawing the rest are cut from |

A `.png` is not optional on any platform, and an `.ico` is not optional on
Windows: the build stops before the bundler is reached without them.

## Drawing them again

```sh
python3 tools/icon.py path/to/Literata.ttf   # writes source.png
npm run tauri icon src-tauri/icons/source.png
python3 tools/ico.py                         # writes icon.ico
```

The last step is separate because `tauri icon` treats every platform's icon as
the same square. It is not. Apple's grid asks for the mark to sit on 824 of
1024 pixels with air around it, which the system then draws into; Windows draws
nothing around an icon, so the same file would show a small tile in a large
empty square. `tools/ico.py` cuts the content square out first.
