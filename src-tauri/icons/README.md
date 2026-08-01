# Icons

This directory is empty on purpose: an application icon is a drawing, and
drawing one is not something a build step should improvise.

Nothing here can be built until it is filled. `tauri.conf.json` lists these
files under `bundle.icon`, and the build reads two of them:

| File | Needed for |
| --- | --- |
| `icon.icns` | the icon in the Dock, the Finder and the About panel |
| `32x32.png` | the first `.png` in the list, which `tauri::generate_context!` compiles into the binary as the default window icon |
| `128x128.png`, `128x128@2x.png` | the bundler's other sizes |
| `icon.ico` | Windows only; listed so the same config builds there |

The first two are not optional. A build with no `.png` present stops at
compile time, before the bundler is reached.

## Generating them

From the repository root, with one square source image:

```
npm run tauri icon path/to/source.png
```

The source should be at least 1024×1024, RGBA, square, and drawn with a little
transparent margin — macOS trims nothing for you. The command writes every file
above into this directory, along with the Windows Store and mobile sizes, which
are unused here and can be left where they land.
