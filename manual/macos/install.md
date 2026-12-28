<!-- doc: id=install-macos; type=howto; title=Install on macOS; order=200; parent=overview -->
# Install on macOS

1. Download `txtkit-<version>-macos-universal.dmg` from the
   [latest release](https://github.com/pascalgroner/txtkit-rs/releases/latest).
2. Open it and drag txtkit onto Applications.
3. Start txtkit from Applications. It is notarised by Apple. Version 0.9.148 and older are not: at their first start
   right-click `txtkit.app`, choose Open and confirm.

The app runs on Intel and Apple silicon Macs.

## Open files from Finder

Right-click a text or source file, choose **Open With**, then **txtkit**. Dropping a file on the Dock icon and
`open -a txtkit <file>` work too. The file opens in a new tab of the running window.

To open a type in txtkit with a double-click, switch it on under Settings > System.
 Settings > System adds a `txtkit` command for the terminal.
