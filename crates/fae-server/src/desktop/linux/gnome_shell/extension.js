// Tells Fae which window someone uses, which GNOME tells to nobody else. And asks for passwords here.

import Gio from 'gi://Gio';
import Shell from 'gi://Shell';
import St from 'gi://St';

import * as Main from 'resource:///org/gnome/shell/ui/main.js';

const ABOUT = `<node>
  <interface name="org.fae.InFront">
    <method name="Look">
      <arg type="as" direction="out"/>
      <arg type="ai" direction="out"/>
    </method>
    <method name="Icon">
      <arg type="ay" direction="out"/>
    </method>
  </interface>
</node>`;

const ICON_SIZE = 64;

// Whether this person's desktop should open without the overview, as Ubuntu's does. The dock sees to
// that only if there is a monitor from the start.
function opensWithoutOverview() {
    const dock = 'org.gnome.shell.extensions.dash-to-dock';
    const wish = 'disable-overview-on-startup';
    const schema = Gio.SettingsSchemaSource.get_default()?.lookup(dock, true);
    return schema?.has_key(wish) && new Gio.Settings({settings_schema: schema}).get_boolean(wish);
}

// For each login, the system lets only one GNOME ask for the passwords of administrators. If someone is
// also signed in at the computer, its monitor would show what programs from here ask. But whoever asks for
// a single program comes first, so GNOME's usual window is registered for each of them.
class Questions {
    async start() {
        const [{default: Agent}, {default: Polkit}, {Component}] = await Promise.all([
            import('gi://PolkitAgent'),
            import('gi://Polkit'),
            import('resource:///org/gnome/shell/ui/components/polkitAgent.js'),
        ]);
        const known = new Set();
        const agent = new Component();
        const user = new Gio.Credentials().get_unix_user();
        this._ask = process => {
            if (process <= 0 || known.has(process))
                return;
            known.add(process);
            try {
                const {NONE} = Agent.RegisterFlags;
                const subject = Polkit.UnixProcess.new_for_owner(process, 0, user);
                // GNOME's own `register` is for the whole login.
                Agent.Listener.prototype.register.call(agent, NONE, subject, `/org/fae/Questions/${process}`, null);
            } catch (reason) {
                console.warn(`Passwords for ${process} may be asked for elsewhere: ${reason.message}`);
            }
        };
        // It asks for itself, and for what it starts.
        this._ask(new Gio.Credentials().get_unix_pid());
        for (const window of global.display.list_all_windows())
            this._ask(window.get_pid());
        global.display.connectObject('window-created', (_, window) => this._ask(window.get_pid()), this);
    }

    stop() {
        global.display.disconnectObject(this);
    }
}

export default class InFront {
    enable() {
        this._questions = new Questions();
        this._questions.start().catch(reason => console.warn(`Passwords may be asked for elsewhere: ${reason.message}`));
        this._object = Gio.DBusExportedObject.wrapJSObject(ABOUT, this);
        this._object.export(Gio.DBus.session, '/org/fae/InFront');
        if (Main.layoutManager._startingUp && opensWithoutOverview())
            Main.layoutManager.connectObject('startup-complete', () => Main.overview.hide(), this);
    }

    disable() {
        this._questions.stop();
        this._questions = null;
        Main.layoutManager.disconnectObject(this);
        this._object.unexport();
        this._object = null;
    }

    // The app's entry, its name, what its window calls it and the window's title. Then the
    // window's left, top, right and bottom edge. Both are empty if there is none.
    Look() {
        const window = global.display.focus_window;
        if (!window)
            return [[], []];
        const app = Shell.WindowTracker.get_default().get_window_app(window);
        const {x, y, width, height} = window.get_frame_rect();
        const names = [app?.get_id(), app?.get_name(), window.get_wm_class(), window.get_title()];
        return [names.map(name => name ?? ''), [x, y, x + width, y + height]];
    }

    Icon() {
        const window = global.display.focus_window;
        const app = window && Shell.WindowTracker.get_default().get_window_app(window);
        const icon = app?.get_icon();
        const found = icon && new St.IconTheme().lookup_by_gicon(icon, ICON_SIZE, 0);
        if (!found)
            return [];
        const [, png] = found.load_icon().save_to_bufferv('png', [], []);
        return png;
    }
}
