#!/bin/sh
# Installs Régie for the current user: the two programs in ~/.cargo/bin, and a launcher with its
# icon so that the window is found in the menu of the desktop. Run it from the folder of the
# sources, next to the folders of Tessiture, Épure and Relief.
set -eu
here=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cargo install --path "$here" --locked "$@"
data=${XDG_DATA_HOME:-$HOME/.local/share}
mkdir -p "$data/applications" "$data/icons/hicolor/scalable/apps"
cp "$here/packaging/regie.svg" "$data/icons/hicolor/scalable/apps/regie.svg"
# The launcher names the program by its full path: the menu does not always know ~/.cargo/bin.
sed "s|^Exec=regie-gui|Exec=${CARGO_HOME:-$HOME/.cargo}/bin/regie-gui|" "$here/packaging/regie.desktop" > "$data/applications/regie.desktop"
echo "Régie: regie and regie-gui installed, launcher in $data/applications"
