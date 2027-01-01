// Talks to the desktop and shows its pictures, apart from the page, so that neither waits
// for the other.

import {
  type Answer,
  type Choice,
  type Input,
  LIMITS,
  LOOKS,
  type Mark,
  type Person,
  type Place,
  type Recorded,
  type Said,
  type Shown,
  type State,
  STATES,
  type Stroke,
  TOOLS,
  type ToPage,
  type ToWorker,
  type Watching,
} from "./between.ts";
import { Connection } from "./connection.ts";
import { Copies } from "./copies.ts";
import { Courier, isWish, type Wish } from "./courier.ts";
import {
  Access,
  type Answer as AnswerMessage,
  type Cursor,
  type Filmed as FilmedMessage,
  FilesTold,
  type Line as LineMessage,
  type Look as LookMessage,
  type Mark as MarkMessage,
  type Message,
  type Person as PersonMessage,
  type Point,
  RecordingsTold,
  type Said as SaidMessage,
  type Shown as ShownMessage,
  type Sound as SoundMessage,
  ToClient,
  type ToServer,
  type Tool as ToolMessage,
} from "./messages.ts";
import type { Filmed } from "./filming.ts";
import { Hearing } from "./hearing.ts";
import { Speaking } from "./speaking.ts";
import { type Painter, createPainter } from "./painter.ts";
import { Pictures } from "./pictures.ts";
import { Player } from "./player.ts";
import { Turns, watchScreen } from "./screen.ts";
import { Service } from "./service.ts";
import type { Lane } from "./speaker.ts";
import { Strips } from "./strips.ts";
import { VERSION } from "./version.ts";
import { decodesAv1 } from "./video.ts";

/** How long to wait between two attempts to come back. */
const PAUSE = 1000;

type Start = Extract<ToWorker, { does: "start" }>;

/** Why a connection ended. */
type End = { why: "lost" } | Final;

type Final = {
  /** The desktop refuses a proof. */
  why: "refused" | "final";
  reason: string;
};

let current: Connection | undefined;

/** When the page last asked how the picture arrives. */
let asked = 0;

/** Of the managed service. */

/** None for someone with a link. */
let service: Service | undefined;

/** Tells the desktop its password, if it asks for that. */
let answer: ((text: string) => void) | undefined;

/** Shows that the person has entered it a moment ago. */
let passed = new Uint8Array();

/** The desktop counts in 256ths of a pixel. */
function part(place: number): number {
  return Math.round(place * 256);
}

function tell(message: ToPage): void {
  self.postMessage(message);
}

self.onmessage = ({ data }: MessageEvent<ToWorker>) => {
  if (data.does === "start") {
    run(data).then(
      ({ reason, why }) => tell({ tells: "ended", reason, isRefused: why === "refused" }),
      (reason: Error) => tell({ tells: "ended", reason: reason.message, isRefused: false }),
    );
  } else if (data.does === "play to") {
    Object.values(hearings).forEach((hearing) => hearing.playTo(data.speaker));
  } else if (data.does === "speak") {
    speaking.listenTo(data.from);
  } else if (data.does === "film") {
    current?.send((message) => writeFilmed(message._initFilm(), data));
  } else if (data.does === "talk") {
    talking.listenTo(data.from);
  } else if (data.does === "show face") {
    current?.send((message) => writeFilmed(message._initShowFace(), data));
  } else if (data.does === "offer") {
    copies.offer(data.things, data.number, data.pastes);
  } else if (isWatching(data)) {
    watch(data);
  } else if (isInput(data)) {
    if (data.does === "ask for quality") {
      asked = performance.now();
    }
    if (data.does === "listen") {
      listens = data.isOn;
    } else if (data.does === "call") {
      isMuted = data.isMuted;
    }
    current?.send((message) => write(data, message));
  } else if (isWish(data)) {
    courier.wish(data);
  } else if (service) {
    service.hear(data);
  } else if (data.does === "answer") {
    answer?.(data.text);
  }
};

const speaking = new Speaking((number, packet) => {
  current?.say((message) => writeSound(message._initSpeak(), number, packet));
});

/** For the call. What is left of the last sound after someone muted themselves isn't sent. */
let isMuted = true;
const talking = new Speaking((number, packet) => {
  if (!isMuted) {
    current?.say((message) => writeSound(message._initTalk(), number, packet));
  }
});

function writeSound(sound: SoundMessage, number: number, packet: Uint8Array): void {
  sound.number = BigInt(number);
  sound._initPacket(packet.length).copyBuffer(packet);
}

function writeFilmed(picture: FilmedMessage, { number, isWhole, data }: Filmed): void {
  picture.number = BigInt(number);
  picture.isWhole = isWhole;
  picture._initData(data.length).copyBuffer(data);
}

/** Those that play now. */
const playing = new Set<Lane>();
const hearings = Object.fromEntries(
  (["desktop", "call", "recorded call"] as const).map((lane) => [
    lane,
    new Hearing(lane, (isPlaying) => {
      isPlaying ? playing.add(lane) : playing.delete(lane);
      tell({ tells: "sound", isPlaying: playing.size > 0 });
    }),
  ]),
) as Record<Lane, Hearing>;

const courier = new Courier(tell, (write) => {
  current?.send((message) => write(message._initFiles()));
});

const copies = new Copies(
  (things, number) => tell({ tells: "copied", things, number }),
  (write) => current?.send((message) => write(message._initCopied())),
);

/** What this person watches instead of the desktop as it is now. */
let player: Player | undefined;

/** Whether they want to hear anything. */
let listens = false;

function isWatching(data: Choice | Input | Watching): data is Watching {
  return ["watch", "seek", "run", "peek", "stop watching"].includes(data.does);
}

function watch(data: Watching): void {
  switch (data.does) {
    case "watch":
      player?.close();
      player = new Player(
        data.recording,
        // Only those who are connected can watch.
        createPainter(data.canvas, strips!.exports),
        strips!,
        (write) => current?.send((message) => write(message._initRecordings())),
        tell,
        (lane, number, packet) => listens && hearings[lane].hear(number, packet),
        (message) => readShown(message.shown),
      );
      break;
    case "seek":
      player?.seek(data.at);
      break;
    case "run":
      player?.play(data.isPlaying, data.speed);
      break;
    case "peek":
      void player?.peek(data.at);
      break;
    case "stop watching":
      player?.close();
      player = undefined;
      // The pictures since then weren't decoded.
      current?.send((message) => (message.startOver = true));
  }
}

function isInput(data: Choice | Input): data is Exclude<Input, Wish | { does: "offer" }> {
  return !["answer", "open", "begin"].includes(data.does) && !isWish(data);
}

function write(input: Exclude<Input, Wish | { does: "offer" }>, message: ToServer): void {
  switch (input.does) {
    case "key":
    case "button": {
      const pressed = input.does === "key" ? message._initKey() : message._initButton();
      pressed.code = input.code;
      pressed.down = input.down;
      break;
    }
    case "finger": {
      const finger = message._initFinger();
      finger.number = input.number;
      finger.x = part(input.x);
      finger.y = part(input.y);
      finger.isDown = input.down;
      break;
    }
    case "play": {
      const pad = message._initGamepad();
      pad.number = input.number;
      pad.isThere = input.isThere;
      pad.buttons = input.buttons;
      [pad.leftX, pad.leftY, pad.rightX, pad.rightY] = input.axes;
      [pad.leftTrigger, pad.rightTrigger] = input.triggers;
      break;
    }
    case "stylus": {
      const stylus = message._initStylus();
      stylus.x = part(input.x);
      stylus.y = part(input.y);
      stylus.pressure = Math.round(input.pressure * 0xffff);
      stylus.tiltX = input.tiltX;
      stylus.tiltY = input.tiltY;
      stylus.rotation = input.rotation;
      stylus.isNear = input.near;
      stylus.isDown = input.down;
      stylus.isEraser = input.eraser;
      stylus.buttons = input.buttons;
      break;
    }
    case "point":
    case "scroll": {
      const place = input.does === "point" ? message._initPointer() : message._initScroll();
      place.x = input.x;
      place.y = input.y;
      break;
    }
    case "clippings": {
      const clippings = message._initClippings();
      clippings.about = input.about;
      clippings._initData(input.data.length).copyBuffer(input.data);
      break;
    }
    case "learn": {
      const list = message._initCharacters(input.characters.length);
      input.characters.forEach(({ code, level, character }, i) => {
        const item = list.get(i);
        item.code = code;
        item.level = level;
        item.character = character;
      });
      break;
    }
    case "write":
      message.text = input.text;
      break;
    case "resize": {
      const size = message._initResize();
      size.width = input.width;
      size.height = input.height;
      size.percent = input.percent;
      break;
    }
    case "allow": {
      const change = message._initSetAccess();
      change.person = input.person;
      change.access = input.control ? Access.CONTROL : Access.WATCHING;
      break;
    }
    case "remove":
      message.remove = input.person;
      break;
    case "ask for control":
      message.askForControl = true;
      break;
    case "draw":
      writeLine(input.line, input.on === "board" ? message._initOnBoard()._initDraw() : message._initDraw());
      break;
    case "erase":
      writeMark(input.mark, input.on === "board" ? message._initOnBoard()._initErase() : message._initErase());
      break;
    case "undo":
      input.on === "board" ? (message._initOnBoard().undo = true) : (message.undoDrawing = true);
      break;
    case "clear":
      input.on === "board" ? (message._initOnBoard().clear = true) : (message.clearDrawings = true);
      break;
    case "point on the board": {
      const point = message._initOnBoard()._initPoint();
      point.x = input.place.x;
      point.y = input.place.y;
      break;
    }
    case "light": {
      const light = message._initLight();
      const place = light._initPlace();
      place.x = input.place.x;
      place.y = input.place.y;
      light.radius = input.radius;
      break;
    }
    case "fit everyone":
      message.fitEveryone = input.isOn;
      break;
    case "limit":
      message.limit = input.rate;
      break;
    case "video": {
      const video = message._initVideo();
      video.ideal = input.ideal;
      video.most = input.most;
      break;
    }
    case "use less data":
      message.lessData = input.isOn;
      break;
    case "listen":
      message.listen = input.isOn;
      break;
    case "call": {
      const call = message._initCall();
      call.isIn = input.isIn;
      call.isMuted = input.isMuted;
      call.hasCamera = input.hasCamera;
      break;
    }
    case "make a code":
      message.makeCode = input.reached;
      break;
    case "ask for quality":
      message.askForQuality = true;
      break;
    case "say":
      writeMessage(input, message._initSay());
      break;
    case "react": {
      const reaction = message._initReact();
      reaction.message = input.message;
      reaction.emoji = input.emoji;
      reaction.isOn = input.isOn;
      break;
    }
    case "unsay":
      message.unsay = input.message;
      break;
    case "stop answer":
      message.stopAnswer = input.message;
      break;
    case "decide": {
      const decision = message._initDecide();
      decision.message = input.message;
      decision.choice = input.choice;
      break;
    }
    case "type in the chat":
      message.typing = true;
      break;
    case "point as":
      message.pointAs = LOOKS.indexOf(input.look) as LookMessage;
      break;
    case "list":
      message._initFiles().list = input.folder;
      break;
    case "record":
      message.record = input.isOn;
      break;
    case "remember":
      message.remember = input.minutes;
      break;
    case "list recordings":
      message._initRecordings().list = true;
      break;
    case "delete recording":
      message._initRecordings().delete = input.id;
      break;
    case "search recordings": {
      const search = message._initRecordings()._initSearch();
      search.recording = input.recording;
      search.words = input.words;
      search.app = input.only.app;
      search.kind = input.only.kind;
      break;
    }
    case "ask about recording": {
      const question = message._initRecordings()._initAsk();
      question.number = input.number;
      question.agent = input.agent;
      question.recording = input.recording;
      question.since = input.since;
      question.until = input.until;
      question.clock = input.clock;
      question.text = input.text;
      break;
    }
    case "stop asking":
      message._initRecordings().stopAsking = true;
  }
}

function writeLine(line: Stroke, message: LineMessage): void {
  message.starts = line.starts;
  message.number = line.number;
  message.tool = TOOLS.indexOf(line.tool) as ToolMessage;
  message.text = line.text;
  message.size = line.size;
  const points = message._initPoints(line.points.length);
  line.points.forEach(({ x, y }, i) => {
    const point = points.get(i);
    point.x = x;
    point.y = y;
  });
}

function writeMark(mark: Mark, message: MarkMessage): void {
  message.person = mark.person;
  message.number = mark.number;
}

function writeMessage(input: Extract<Input, { does: "say" }>, message: Message): void {
  message.text = input.text;
  message.replyTo = input.replyTo;
  message.changes = input.changes;
  message._initImage(input.image.length).copyBuffer(input.image);
}

function readSaid(said: SaidMessage): Said {
  const { number, person, name, text, time, isYou, replyTo, hasChanged, isGone, hasImage } = said;
  return {
    number,
    person,
    name,
    text,
    time: Number(time),
    isYou,
    replyTo,
    hasChanged,
    isGone,
    reactions: said.reactions.map(({ emoji, names, isYours }) => ({
      emoji,
      names: [...names],
      isYours,
    })),
    // The message itself is gone after this.
    image: said.image.toUint8Array().slice(),
    hasImage,
    ...(said._hasAnswer() ? { answer: readAnswer(said.answer) } : {}),
  };
}

function readPerson({ number, name, access, isYou, asksForControl, picture, isAgent }: PersonMessage): Person {
  return {
    number,
    name,
    access: access === Access.OWNER ? "owner" : access === Access.CONTROL ? "control" : "watching",
    isYou,
    asksForControl,
    isAgent,
    // The message itself is gone after this.
    picture: picture.toUint8Array().slice(),
  };
}

function readAnswer(answer: AnswerMessage): Answer {
  const { state, steps, mayDecide } = answer;
  // Whatever is new, nothing goes on.
  const read = (state: number): State => STATES[state] ?? "stopped";
  const allowed = answer._hasPermission() ? answer.permission : undefined;
  return {
    state: read(state),
    steps: steps.map(({ title, state }) => ({ title, state: read(state) })),
    ...(allowed && {
      permission: {
        title: allowed.title,
        detail: allowed.detail,
        choices: allowed.choices.map(({ id, name, isYes }) => ({ id, name, isYes })),
      },
    }),
    mayDecide,
  };
}

/** Not before the first connection. */
let strips: Strips | undefined;

/** Returns why it ended. */
async function run(start: Start): Promise<Final> {
  void watchScreen((rate) => {
    screenRate = rate;
    tellScreenRate?.(rate);
  });
  const { canvas, address, signIn, showsCertificate, comesBack } = start;
  let { proofs } = start;
  strips = await Strips.load(fetch("/canvas.wasm"));
  const painter = createPainter(canvas, strips.exports);
  service = signIn && new Service(signIn, tell);
  let wasConnected = false;
  while (true) {
    const end = await connect(address, showsCertificate, proofs[0], painter, (token) => {
      proofs = [token];
      wasConnected = true;
    });
    if (end.why === "lost") {
      if (!wasConnected) {
        return { why: "final", reason: "Can't connect. The desktop may be closed, or the server may be offline." };
      }
      if (!comesBack) {
        const reason = "Connection lost. Reload the page to reconnect.";
        return { why: "final", reason };
      }
      tell({ tells: "lost" });
      await new Promise((resolve) => setTimeout(resolve, PAUSE));
    } else if (end.why === "refused" && proofs.length > 1) {
      proofs = proofs.slice(1);
    } else {
      return end;
    }
  }
}

/** How many pictures per second this screen shows, once that is known. */
let screenRate: number | undefined;
/** Only once there is a desktop. */
let tellScreenRate: ((rate: number) => void) | undefined;

/** With more pictures than this, each has to be drawn at once. */
const MOST_QUEUED = 2;

/** Uses one connection until it ends. */
async function connect(
  address: string,
  showsCertificate: boolean,
  /** None for someone who signs in. */
  proof: Uint8Array | undefined,
  painter: Painter,
  onToken: (token: Uint8Array) => void,
): Promise<End> {
  const pictures = new Pictures(painter, strips!);
  const canAv1 = await decodesAv1();
  const turns = new Turns();
  /** How many pictures aren't shown yet. */
  let queued = 0;
  let size = "";
  let hasColor: boolean | undefined;
  /** Since the page last asked. */
  let since = { at: performance.now(), frames: 0, bytes: 0 };

  /** `there` is when all of it was there, and it `waited` so long after that. */
  function confirm(picture: bigint, there: number, waited: number): void {
    connection.send((message) => {
      const arrived = message._initArrived();
      arrived.picture = picture;
      arrived.waited = Math.round(waited * 1000);
      arrived.there = BigInt(Math.round(there * 1000));
    });
  }

  function sayHello(): void {
    connection.send((message) => {
      const hello = message._initHello();
      hello.version = VERSION;
      hello._initPassed(passed.length).copyBuffer(passed);
      if (proof) {
        hello._initSecret(proof.length).copyBuffer(proof);
      }
    });
  }

  /** `arrivedAt` is when all of it was `there`, less what others had waited for the screen until then. */
  async function handle(message: ToClient, there: number, arrivedAt: number): Promise<End | undefined> {
    if (service?.handle(message)) {
      const which = message.which();
      if (which === ToClient.OPENED_DESKTOP || which === ToClient.OPENED_DESKTOP_ON) {
        sayHello();
      }
      return service.isAway ? { why: "lost" } : undefined;
    }
    switch (message.which()) {
      case ToClient.WELCOME: {
        const { title, token, sizeStays } = message.welcome;
        const kept = token.toUint8Array().slice();
        passed = new Uint8Array(message.welcome.passed.toUint8Array());
        onToken(kept);
        tell({ tells: "connected", title, token: kept, sizeStays });
        courier.connected();
        connection.send((message) => (message.decodesAv1 = canAv1));
        tellScreenRate = (rate) => connection.send((message) => (message.screenRate = rate));
        if (screenRate) {
          tellScreenRate(screenRate);
        }
        break;
      }
      case ToClient.QUESTION: {
        const { text, isSecret } = message.question;
        tell({ tells: "question", text, isSecret });
        break;
      }
      case ToClient.PICTURE: {
        const { picture } = message;
        if (player) {
          // Nobody sees it now, and the recording needs the time.
          queued--;
          confirm(picture.number, there, 0);
          break;
        }
        // Not how long it waits for the screen, so that the desktop doesn't send more than this can
        // decode.
        let isDecoded = false;
        const decoded = (): void => {
          isDecoded = true;
          confirm(picture.number, there, Math.max(performance.now() - turns.waited - arrivedAt, 0));
        };
        const takeTurn = async (): Promise<void> => {
          decoded();
          if (queued <= MOST_QUEUED) {
            await turns.take();
          }
        };
        const isShown = await pictures.show(picture, takeTurn).catch((reason: unknown) => {
          console.warn("Fae needs a whole picture:", reason);
          connection.send((message) => (message.startOver = true));
          return false;
        });
        if (!isDecoded) {
          decoded();
        }
        queued--;
        since.frames += Number(isShown);
        if (isShown && size !== `${picture.width} ${picture.height}`) {
          size = `${picture.width} ${picture.height}`;
          tell({ tells: "size", width: picture.width, height: picture.height });
        }
        if (isShown && hasColor !== painter.hasDetails) {
          hasColor = painter.hasDetails;
          tell({ tells: "color", isFull: hasColor });
        }
        break;
      }
      case ToClient.CURSOR:
        tell(await readCursor(message.cursor));
        break;
      case ToClient.PEOPLE:
        tell({ tells: "people", people: message.people.map(readPerson) });
        break;
      case ToClient.FIT: {
        const { width, height, isOn } = message.fit;
        tell({ tells: "fit", fit: { width, height, isOn } });
        break;
      }
      case ToClient.MAY_CHAT:
        tell({ tells: "may chat", isAllowed: message.mayChat });
        break;
      case ToClient.APP: {
        const { title, icon } = message.app;
        tell({ tells: "app", title, icon: new Uint8Array(icon.toUint8Array()) });
        break;
      }
      case ToClient.CODE: {
        const { link, squares } = message.code;
        tell({ tells: "code", link, squares: new Uint8Array(squares.toUint8Array()) });
        break;
      }
      case ToClient.MAY_LISTEN:
        tell({ tells: "may listen", isAllowed: message.mayListen });
        break;
      case ToClient.WANT_MICROPHONE:
        tell({ tells: "wants the microphone", app: message.wantMicrophone });
        break;
      case ToClient.WANT_CAMERA: {
        const { app, width, height } = message.wantCamera;
        tell({ tells: "wants the camera", app, width, height });
        break;
      }
      case ToClient.FILMED:
        tell({ tells: "filmed", number: Number(message.filmed) });
        break;
      case ToClient.MAY_CALL: {
        const { joins, showsCamera } = message.mayCall;
        tell({ tells: "may call", joins, showsCamera });
        break;
      }
      case ToClient.CALLERS: {
        const callers = message.callers.map(({ person, isMuted, hasCamera, isTalking }) => {
          return { person, isMuted, hasCamera, isTalking };
        });
        tell({ tells: "callers", callers });
        break;
      }
      case ToClient.FACE: {
        const { number, isWhole, data } = message.face.picture;
        const filmed = { number: Number(number), isWhole, data: data.toUint8Array().slice() };
        tell({ tells: "face", person: message.face.person, filmed });
        break;
      }
      case ToClient.FACE_ARRIVED:
        tell({ tells: "face arrived", number: Number(message.faceArrived) });
        break;
      case ToClient.WANT_FACE:
        tell({ tells: "wants a face" });
        break;
      case ToClient.SHAKE: {
        const { number, slow, fast, millis } = message.shake;
        tell({ tells: "shake", number, slow, fast, millis });
        break;
      }
      case ToClient.WANT_CARDS:
        // Browsers don't let pages use smart cards. The desktop shouldn't wait for them.
        if (message.wantCards) {
          connection.send((answer) => answer._initCardReaders(0));
        }
        break;
      case ToClient.TYPING:
        tell({ tells: "typing", people: [...message.typing] });
        break;
      case ToClient.SAID:
        tell({ tells: "said", said: message.said.map(readSaid) });
        break;
      case ToClient.QUALITY: {
        const now = performance.now();
        const { limit, onGpu, missed, processor, graphics } = message.quality;
        const { received } = connection;
        const seconds = (now - since.at) / 1000;
        tell({
          tells: "quality",
          quality: {
            delay: now - asked,
            framesPerSecond: since.frames / seconds,
            dropped: missed / Math.max(since.frames + missed, 1),
            kilobitsPerSecond: ((received - since.bytes) * 8) / 1000 / seconds,
            limit: LIMITS[limit] ?? "nothing",
            isOnGpu: onGpu,
            processor,
            graphics,
          },
        });
        since = { at: now, frames: 0, bytes: received };
        break;
      }
      case ToClient.SHOWN:
        tell({ tells: "shown", on: "desktop", shown: readShown(message.shown) });
        break;
      case ToClient.MAY_USE_BOARD:
        tell({ tells: "may use the board", isAllowed: message.mayUseBoard });
        break;
      case ToClient.BOARD:
        tell({ tells: "shown", on: "board", shown: readShown(message.board) });
        break;
      case ToClient.COPIED:
        copies.hear(message.copied);
        break;
      case ToClient.CLIPPINGS: {
        const { about, data } = message.clippings;
        const part = data.toUint8Array().slice() as Uint8Array<ArrayBuffer>;
        tell({ tells: "clippings", about, data: part });
        break;
      }
      case ToClient.BLOCKED:
        tell({ tells: "blocked", reason: message.blocked });
        break;
      case ToClient.PROBLEM: {
        const { title, text, command } = message.problem;
        tell({ tells: "problem", title, text, command });
        break;
      }
      case ToClient.ANNOUNCEMENT:
        tell({ tells: "announcement", text: message.announcement });
        break;
      case ToClient.RECORDING: {
        const { by, remembers, mayRecord, mayWatch, mostRemembered } = message.recording;
        tell({
          tells: "recording",
          recording: { by, remembers, mayRecord, mayWatch, mostRemembered },
        });
        break;
      }
      case ToClient.REFUSED:
        return { why: "refused", reason: message.refused };
      case ToClient.ENDED:
        return { why: "final", reason: message.ended };
      // A newer desktop may send things that this version doesn't know.
    }
    return undefined;
  }

  let finish: (end: End) => void;
  const ended = new Promise<End>((resolve) => (finish = resolve));
  // One after the other, in the order in which they came.
  let last = Promise.resolve();
  answer = (text) => connection.send((message) => (message.answer = text));
  const connection = new Connection(
    address,
    showsCertificate,
    () => (service ? service.begin((write) => connection.send(write)) : sayHello()),
    (message) => {
      // Neither of these waits for pictures. How long files take decides how fast they go.
      if (message.which() === ToClient.FILES) {
        hearFiles(message.files);
        return;
      }
      if (message.which() === ToClient.SOUND) {
        const { number, packet } = message.sound;
        if (!player) {
          hearings.desktop.hear(Number(number), packet.toUint8Array());
        }
        return;
      }
      if (message.which() === ToClient.VOICES) {
        const { number, packet } = message.voices;
        hearings.call.hear(Number(number), packet.toUint8Array());
        return;
      }
      if (message.which() === ToClient.RECORDINGS) {
        hearRecordings(message.recordings);
        return;
      }
      if (message.which() === ToClient.PICTURE && ++queued > MOST_QUEUED) {
        turns.hurry();
      }
      const there = performance.now();
      const arrivedAt = there - turns.waited;
      last = last
        .then(() => handle(message, there, arrivedAt))
        .then(
          (end) => end && finish(end),
          (reason: Error) => finish({ why: "final", reason: reason.message }),
        );
    },
    // The last messages can say why.
    () => void last.then(() => finish({ why: "lost" })),
  );
  current = connection;
  const end = await ended;
  connection.close();
  pictures.close();
  return end;
}

function readShown(shown: ShownMessage): Shown {
  const { cleared, undone, erased, lines, pointers } = shown;
  const place = ({ x, y }: Point): Place => ({ x, y });
  return {
    cleared: cleared.map((person) => person),
    undone: undone.map((person) => person),
    erased: erased.map(({ person, number }) => ({ person, number })),
    // Something from a newer version is like the first.
    lines: lines.map(({ person, number, starts, tool, points, text, size }) => ({
      person,
      number,
      starts,
      text,
      size,
      tool: TOOLS[tool] ?? "pen",
      points: points.map(place),
    })),
    pointers: pointers.map((pointer) => ({
      person: pointer.person,
      place: place(pointer.place),
      look: LOOKS[pointer.look] ?? "name",
    })),
    light: shown._hasLight()
      ? {
          person: shown.light.person,
          place: place(shown.light.place),
          radius: shown.light.radius,
        }
      : undefined,
  };
}

function hearRecordings(told: RecordingsTold): void {
  switch (told.which()) {
    case RecordingsTold.LIST: {
      const recordings = told.list.map(
        ({ id, title, by, started, milliseconds, bytes, isOn, isMemory }): Recorded => ({
          id,
          title,
          by,
          started: Number(started),
          milliseconds,
          bytes: Number(bytes),
          isOn,
          isMemory,
        }),
      );
      tell({ tells: "recordings", recordings });
      break;
    }
    case RecordingsTold.OPENED:
      player?.opened(told.opened);
      break;
    case RecordingsTold.PIECE:
      player?.arrived(told.piece);
      break;
    case RecordingsTold.FOUND: {
      const { words, moments } = told.found;
      tell({
        tells: "found moments",
        words,
        moments: moments.map(({ recording, at, app, title, text, place }) => {
          const { x, y, width, height } = place;
          return { recording, at, app, title, text, place: { x, y, width, height } };
        }),
      });
      break;
    }
    case RecordingsTold.ANSWER: {
      const { number, text, isDone, problem } = told.answer;
      tell({ tells: "answered", number, text, isDone, problem });
      break;
    }
    case RecordingsTold.APPS:
      player?.hearApps(told.apps);
      break;
    case RecordingsTold.PROBLEM:
      tell({ tells: "recording problem", reason: told.problem.reason });
  }
}

function hearFiles(told: FilesTold): void {
  if (courier.hear(told)) {
    return;
  }
  switch (told.which()) {
    case FilesTold.MAY_USE: {
      const { send, get, pause, videos } = told.mayUse;
      tell({ tells: "may copy files", canSend: send, canGet: get, canPause: pause, canExport: videos });
      break;
    }
    case FilesTold.FOLDER: {
      const { path, problem, entries } = told.folder;
      const read = entries.map(({ name, isFolder, size, changed }) => ({
        name,
        isFolder,
        size: Number(size),
        changed: Number(changed),
      }));
      tell({ tells: "folder", folder: { path, problem, entries: read } });
    }
  }
}

async function readCursor(cursor: Cursor): Promise<ToPage> {
  const { width, height, hotspotX: x, hotspotY: y } = cursor;
  if (width === 0 || height === 0) {
    return { tells: "cursor", image: undefined, x, y };
  }
  const pixels = new Uint8ClampedArray(cursor.pixels.toUint8Array());
  for (let i = 0; i < pixels.length; i += 4) {
    const alpha = pixels[i + 3]!;
    for (let color = i; alpha > 0 && color < i + 3; color++) {
      pixels[color] = (pixels[color]! * 255) / alpha;
    }
  }
  const canvas = new OffscreenCanvas(width, height);
  canvas.getContext("2d")!.putImageData(new ImageData(pixels, width, height), 0, 0);
  return { tells: "cursor", image: await canvas.convertToBlob(), x, y };
}
