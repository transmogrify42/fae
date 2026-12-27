// Tells Fae which window someone uses. KWin tells that to nobody else.

function tell() {
    const window = workspace.activeWindow;
    const {x, y, width, height} = window?.frameGeometry ?? {};
    const front = window && {
        entry: `${window.desktopFileName}`,
        class: `${window.resourceClass}`,
        title: `${window.caption}`,
        area: [x, y, x + width, y + height].map(Math.round),
    };
    callDBus('org.fae.InFront', '/org/fae/InFront', 'org.fae.InFront', 'Tell', JSON.stringify(front ?? null));
}

let last = null;

function follow(window) {
    for (const change of ['captionChanged', 'desktopFileNameChanged', 'frameGeometryChanged']) {
        last?.[change].disconnect(tell);
        window?.[change].connect(tell);
    }
    last = window;
    tell();
}

workspace.windowActivated.connect(follow);
workspace.windowRemoved.connect(window => {
    if (window === last)
        last = null;
});
follow(workspace.activeWindow);
