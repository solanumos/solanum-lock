import QtQuick
import QtQuick.Controls
import "alphabets.js" as Alphabets

Rectangle {
  id: root

  readonly property bool contrast: chosen.contrast
  readonly property int sharp: Math.max(1, Math.round(Math.min(width, height) / 1080))
  readonly property real textScale: sharp * (chosen.larger ? 1.5 : 1)
  readonly property real snug: Math.min(1, height / 720)
  readonly property color background: config.background || "#000000"
  readonly property color foreground: config.foreground || "#FFFFFF"
  readonly property color muted: contrast ? root.foreground : config.muted || "#A3A3A3"
  readonly property color panel: contrast ? root.background : config.panel || "#0E0E0E"
  readonly property color line: contrast ? root.foreground : config.line || "#2E2E2E"
  readonly property color shade: config.dim || "#1A1A1A"
  readonly property string fontFamily: config.body || "IBM Plex Sans"
  readonly property string codeFamily: config.code || "JetBrains Mono"
  readonly property string displayFamily: config.display || "Departure Mono"
  readonly property bool half: config.clock === "12h"
  property int userIndex: userModel.lastIndex >= 0 ? userModel.lastIndex : 0
  readonly property var currentUser: users.count > 0 ? users.itemAt(Math.min(userIndex, users.count - 1)) : null
  readonly property bool typed: config.login === "name"
  readonly property string userName: typed ? typedName.text.trim() : currentUser ? currentUser.login : userModel.lastUser
  property int solanumSession: -1
  readonly property int sessionIndex: !userModel.lastUser && solanumSession >= 0 ? solanumSession : Math.max(sessionModel.lastIndex, 0)
  readonly property var layout: keyboard.layouts && keyboard.layouts.length > 1 && keyboard.currentLayout >= 0 && keyboard.currentLayout < keyboard.layouts.length ? keyboard.layouts[keyboard.currentLayout] : null
  readonly property string layoutName: layout ? layout.longName || layout.shortName : ""
  readonly property bool capsLock: keyboard.capsLock || capitals
  readonly property bool blamed: capsLock && failed && !checking && sure === ""
  property bool capitals: false
  property string alphabet: ""
  property bool checking: false
  property int sent: 0
  property bool next: false
  property bool failed: false
  property string told: ""
  property string sure: ""
  property date now: new Date()

  width: 1920
  height: 1080
  color: root.background
  Keys.onPressed: event => {
    if (event.key === Qt.Key_CapsLock && !event.isAutoRepeat)
      capitals = !capitals;
    root.heard(event);
    root.strayed(event);
  }

  function size(pixels) {
    return Math.round(pixels * root.textScale);
  }

  function pixel(pixels) {
    return Math.max(1, Math.round(pixels * root.textScale / 11)) * 11;
  }

  function tall(pixels) {
    return root.pixel(pixels) / 11 * 14;
  }

  function margin(pixels) {
    return Math.round(pixels * root.textScale * root.snug);
  }

  function edge(held) {
    return (held ? 2 : 1) * (root.contrast ? 2 : 1);
  }

  function folded(name) {
    const room = Math.min(root.size(528), root.width - 2 * root.size(28));
    let least = name.length;
    let best = name;
    if (least <= room / root.pixel(22) * 11 / 7)
      return name;
    for (let at = name.indexOf(" "); at >= 0; at = name.indexOf(" ", at + 1)) {
      const longest = Math.max(at, name.length - at - 1);
      if (longest <= least) {
        least = longest;
        best = name.slice(0, at) + "\n" + name.slice(at + 1);
      }
    }
    return best;
  }

  function hint() {
    if (access.activeFocus)
      return "Enter to turn it on or off  ·  Up and Down to move  ·  Esc to close";
    if (button.activeFocus)
      return "Enter for larger text, high contrast or a keyboard  ·  Esc for the password";
    if (typedName.activeFocus)
      return "Enter or Tab for the password";
    if (words.shown().some(word => word.activeFocus))
      return "Enter to press  ·  Left and Right to move  ·  Esc for the password";
    return typed ? "Shift+Tab for the name" : users.count > 1 ? "F1 for the next account" : "";
  }

  function heard(event) {
    const letter = event.text;
    const named = Alphabets.named(letter);
    const cased = named !== "Georgian" && letter.toLowerCase() !== letter.toUpperCase();
    if (letter.length === 1 && cased)
      capitals = (letter === letter.toUpperCase()) !== Boolean(event.modifiers & Qt.ShiftModifier);
    if (cased || named)
      alphabet = named;
  }

  function strayed(event) {
    if (event.modifiers & (Qt.ControlModifier | Qt.AltModifier | Qt.MetaModifier) || !/^[^\x00-\x20\x7f]/.test(event.text))
      return;
    const entry = root.entry();
    entry.forceActiveFocus();
    entry.insert(entry.cursorPosition, event.text);
    root.edited();
  }

  function login() {
    const asked = sure !== "";
    root.edited();
    next = checking && password.text !== "";
    if (checking || asked && !password.text)
      return;
    const secret = password.text;
    sent = secret.length;
    password.text = "";
    checking = true;
    patience.restart();
    sddm.login(root.userName, secret, root.sessionIndex);
  }

  function refused() {
    checking = false;
    failed = true;
  }

  function hasty(action) {
    return think.running && sure !== "" && sure === action;
  }

  function press(action) {
    if (hasty(action))
      return;
    if (action !== "suspend" && sure !== action) {
      sure = action;
      think.restart();
      return;
    }
    sure = "";
    sddm[action]();
  }

  function edited() {
    failed = false;
    told = "";
    next = false;
    sure = "";
  }

  function entry() {
    return typedName.activeFocus || typed && !typedName.text && !password.activeFocus ? typedName : password;
  }

  function back() {
    sure = "";
    root.entry().forceActiveFocus();
  }

  function nextUser() {
    if (typed || checking || users.count < 2)
      return;
    userIndex = (Math.min(userIndex, users.count - 1) + 1) % users.count;
    password.text = "";
    root.edited();
    root.back();
  }

  component Display: Text {
    property int size: 22

    color: root.foreground
    font.family: root.displayFamily
    font.pixelSize: root.pixel(size)
    font.hintingPreference: Font.PreferFullHinting
    textFormat: Text.PlainText
    renderType: Text.NativeRendering
    antialiasing: false
  }

  component Body: Text {
    color: root.muted
    font.family: root.fontFamily
    font.pixelSize: root.size(16)
    horizontalAlignment: Text.AlignHCenter
    textFormat: Text.PlainText
    wrapMode: Text.WordWrap
    renderType: Text.NativeRendering
  }

  component Plate: Rectangle {
    z: -1
    anchors.fill: parent
    anchors.leftMargin: -root.size(8)
    anchors.rightMargin: -root.size(8)
    color: root.foreground
  }

  component Word: Rectangle {
    id: word

    property string label
    property string action
    property bool open: false
    readonly property bool held: activeFocus || point.containsPress
    readonly property bool near: open || point.containsMouse

    signal hit

    onHit: action && root.press(action)
    width: letters.width + 2 * root.size(8)
    height: Math.max(root.size(28), letters.height)
    color: held ? root.foreground : near ? root.shade : "transparent"
    onActiveFocusChanged: {
      root.sure = "";
      access.open = access.open && !(activeFocus && word !== button);
    }
    Keys.onLeftPressed: words.step(word, -1)
    Keys.onRightPressed: words.step(word, 1)
    Keys.onTabPressed: words.step(word, 1) || root.back()
    Keys.onBacktabPressed: words.step(word, -1) || root.back()
    Keys.onReturnPressed: event => event.isAutoRepeat || hit()
    Keys.onEnterPressed: event => event.isAutoRepeat || hit()
    Keys.onSpacePressed: event => event.isAutoRepeat || hit()
    Keys.onEscapePressed: access.open ? access.close() : root.back()

    Display {
      id: letters

      anchors.centerIn: parent
      size: 11
      text: word.label.toUpperCase()
      color: word.held ? root.background : word.near ? root.foreground : root.muted
    }

    MouseArea {
      id: point

      property bool soon: false

      anchors.fill: parent
      hoverEnabled: true
      cursorShape: Qt.PointingHandCursor
      onPressed: soon = root.hasty(word.action)
      onClicked: {
        if (soon)
          return;
        const shut = access.open && word === button;
        if (access.open)
          root.back();
        if (!shut)
          word.hit();
      }
    }
  }

  QtObject {
    id: chosen

    property bool larger: false
    property bool contrast: false
    property bool keyboard: false

    objectName: "chosen"
  }

  Loader {
    id: memory

    objectName: "memory"
    source: "Remembered.qml"
    onLoaded: {
      chosen.larger = item.larger;
      chosen.contrast = item.contrast;
      chosen.keyboard = item.keyboard;
    }
  }

  Shortcut {
    sequences: ["F1", "Alt+U"]
    enabled: !root.typed && users.count > 1
    onActivated: root.nextUser()
  }

  Connections {
    target: sddm

    function onInformationMessage(message) {
      root.told = [root.told, message.trim()].filter(line => line).join("\n");
    }

    function onLoginFailed() {
      if (root.next)
        again.restart();
      else
        root.refused();
    }
  }

  Timer {
    interval: 1000
    running: true
    repeat: true
    onTriggered: root.now = new Date()
  }

  Timer {
    id: think

    interval: 500
  }

  Timer {
    id: again

    interval: 500
    onTriggered: {
      const asked = root.next;
      root.refused();
      if (asked)
        root.login();
    }
  }

  Timer {
    id: patience

    interval: 30000
    onTriggered: root.checking = false
  }

  Repeater {
    model: sessionModel

    delegate: Item {
      required property int index
      required property string file

      Component.onCompleted: {
        if (file.endsWith("solanum.desktop"))
          root.solanumSession = index;
      }
    }
  }

  Repeater {
    id: users

    model: userModel

    delegate: Item {
      required property string name
      required property string realName
      required property string icon
      readonly property string login: name
      readonly property string shown: realName || name
      readonly property string path: icon.startsWith("file://") ? icon.slice(7) : icon
      readonly property string face: path.startsWith("/usr/share/sddm/") ? "" : path
    }
  }

  Image {
    id: wallpaper

    anchors.fill: parent
    visible: !root.contrast
    source: config.wallpaper ? Qt.resolvedUrl(config.wallpaper) : ""
    fillMode: Image.PreserveAspectCrop
    asynchronous: true
  }

  MouseArea {
    anchors.fill: parent
    onPressed: root.back()
  }

  Column {
    id: middle

    readonly property real ceiling: words.y + words.height + root.size(11)
    readonly property real floor: (keys.visible ? keys.y : hintLine.y) - 2 * root.size(11) - root.tall(11)
    readonly property real spare: floor - ceiling - who.height - root.tall(22)
    readonly property bool whole: spare >= root.tall(88) + root.size(66)
    readonly property int clockSize: Math.max(11, Math.min(root.pixel(88), Math.floor((spare - root.size(33)) / 14) * 11))
    readonly property bool timed: keys.visible ? whole : clockSize >= root.pixel(22)
    readonly property bool dated: keys.visible ? whole : spare >= root.size(33)
    readonly property real air: (timed ? clockSize : dated ? root.pixel(22) : 0) / 11 * 3

    objectName: "middle"
    anchors.horizontalCenter: parent.horizontalCenter
    y: {
      const edges = keys.visible ? ceiling + floor : parent.height;
      return Math.floor(Math.max(ceiling, Math.min((edges - height - air) / 2, floor - height)));
    }
    spacing: Math.max(root.size(33), Math.min(root.size(66), spare - (timed ? clock.height : 0)))

    Column {
      anchors.horizontalCenter: parent.horizontalCenter
      visible: middle.timed || middle.dated

      Row {
        anchors.horizontalCenter: parent.horizontalCenter
        visible: middle.timed
        spacing: root.size(11)

        Display {
          id: clock

          objectName: "clock"
          text: Qt.formatTime(root.now, root.half ? "h:mm AP" : "HH:mm").split(" ")[0]
          font.pixelSize: middle.clockSize
        }

        Display {
          objectName: "part"
          anchors.baseline: clock.baseline
          visible: root.half
          text: Qt.formatTime(root.now, "AP")
          color: root.muted
        }
      }

      Display {
        objectName: "date"
        anchors.horizontalCenter: parent.horizontalCenter
        visible: middle.dated
        text: Qt.formatDate(root.now, "dddd d MMMM")
        color: root.muted
      }
    }

    Column {
      id: who

      anchors.horizontalCenter: parent.horizontalCenter
      spacing: root.size(11)

      Image {
        anchors.horizontalCenter: parent.horizontalCenter
        width: root.size(64)
        height: root.size(64)
        visible: !keys.visible && status === Image.Ready
        source: root.currentUser && root.currentUser.face ? "file://" + root.currentUser.face : ""
        fillMode: Image.PreserveAspectCrop
        asynchronous: true
        sourceSize.width: width * 2
        sourceSize.height: height * 2
      }

      Display {
        anchors.horizontalCenter: parent.horizontalCenter
        width: Math.min(implicitWidth, root.width - 2 * root.size(28))
        visible: !root.typed
        horizontalAlignment: Text.AlignHCenter
        wrapMode: Text.Wrap
        maximumLineCount: 2
        elide: Text.ElideRight
        text: root.folded(root.currentUser ? root.currentUser.shown : root.userName)

        Body {
          anchors.left: parent.right
          anchors.leftMargin: root.size(22)
          anchors.baseline: parent.baseline
          visible: users.count > 1
          text: Math.min(root.userIndex, users.count - 1) + 1 + " of " + users.count
        }

        MouseArea {
          anchors.fill: parent
          enabled: users.count > 1
          cursorShape: Qt.PointingHandCursor
          onClicked: root.nextUser()
        }
      }

      Rectangle {
        anchors.horizontalCenter: parent.horizontalCenter
        visible: root.typed
        width: field.width
        height: root.size(50)
        color: root.background
        border.color: typedName.activeFocus ? root.foreground : root.muted
        border.width: root.edge(typedName.activeFocus)

        TextField {
          id: typedName

          objectName: "name"
          anchors.fill: parent
          anchors.leftMargin: root.size(11)
          anchors.rightMargin: root.size(11)
          verticalAlignment: TextInput.AlignVCenter
          inputMethodHints: Qt.ImhNoAutoUppercase | Qt.ImhNoPredictiveText
          color: root.foreground
          font.family: root.codeFamily
          font.pixelSize: root.size(16)
          renderType: TextInput.NativeRendering
          padding: 0
          background: Item {}
          onActiveFocusChanged: access.open = access.open && !activeFocus
          onTextEdited: root.edited()
          onAccepted: password.forceActiveFocus()
          Keys.onPressed: event => root.heard(event)
          Keys.onTabPressed: password.forceActiveFocus()
          Component.onCompleted: {
            if (root.typed)
              forceActiveFocus();
          }
        }

        Text {
          anchors.left: parent.left
          anchors.leftMargin: root.size(11)
          anchors.verticalCenter: parent.verticalCenter
          visible: typedName.text === ""
          text: "Name"
          color: root.muted
          font.family: root.codeFamily
          font.pixelSize: root.size(16)
          renderType: Text.NativeRendering
        }
      }

      Rectangle {
        id: field

        anchors.horizontalCenter: parent.horizontalCenter
        width: Math.min(root.size(352), root.width - 2 * root.size(11))
        height: root.size(50)
        color: root.background
        border.color: password.activeFocus ? root.foreground : root.muted
        border.width: root.edge(password.activeFocus)

        TextField {
          id: password

          objectName: "password"
          anchors.fill: parent
          focus: true
          echoMode: TextInput.Password
          cursorVisible: false
          color: "transparent"
          selectionColor: "transparent"
          selectedTextColor: "transparent"
          font.family: root.codeFamily
          font.pixelSize: root.size(16)
          renderType: TextInput.NativeRendering
          background: Item {}
          cursorDelegate: Item {}
          onActiveFocusChanged: access.open = access.open && !activeFocus
          onTextEdited: root.edited()
          onAccepted: root.login()
          Keys.onPressed: event => root.heard(event)
          Keys.onEscapePressed: {
            text = "";
            root.edited();
          }
          Keys.onTabPressed: button.forceActiveFocus()
          Keys.onBacktabPressed: root.typed ? typedName.forceActiveFocus() : words.shown().pop().forceActiveFocus()
        }

        Row {
          id: dots

          readonly property bool sent: root.checking && password.length === 0
          readonly property int count: sent ? root.sent : password.length
          readonly property int room: Math.max(0, Math.floor((field.width - root.size(22)) / root.size(16)))
          readonly property bool over: count > room

          objectName: "dots"
          anchors.left: parent.left
          anchors.leftMargin: root.size(11)
          anchors.verticalCenter: parent.verticalCenter
          spacing: root.size(8)

          Repeater {
            model: Math.min(dots.count, dots.room)

            Item {
              id: dot

              required property int index
              readonly property bool more: dots.over && index === 0

              width: root.size(8)
              height: root.size(8)

              Rectangle {
                x: dots.over && dots.count % 2 ? parent.width : 0
                width: parent.width
                height: parent.height
                visible: !dot.more
                color: dots.sent ? root.muted : root.foreground
              }

              Repeater {
                model: dot.more ? 3 : 0

                Rectangle {
                  required property int index

                  x: index * 3 * root.size(1)
                  anchors.verticalCenter: parent.verticalCenter
                  width: root.size(2)
                  height: root.size(2)
                  color: root.muted
                }
              }
            }
          }
        }
      }

      Body {
        readonly property bool loud: root.failed || root.sure !== ""

        objectName: "said"
        anchors.horizontalCenter: parent.horizontalCenter
        width: Math.min(implicitWidth, root.width - 2 * root.size(28))
        text: root.sure ? "Press it again to " + (root.sure === "reboot" ? "restart" : "shut down") : root.checking ? "Checking…" : root.blamed ? "That password isn't right. Caps Lock is on" : root.failed ? "That password isn't right" : password.length || !password.focus ? " " : "Type your password, then press Enter"
        color: loud ? root.background : root.muted

        Plate {
          visible: parent.loud
        }
      }
    }
  }

  Body {
    id: lost

    objectName: "lost"
    anchors.horizontalCenter: parent.horizontalCenter
    anchors.top: middle.bottom
    topPadding: root.size(4)
    width: Math.min(implicitWidth, parent.width - 2 * root.size(28))
    maximumLineCount: keys.visible ? 1 : 4
    elide: Text.ElideRight
    visible: text !== ""
    text: root.sure ? "What isn't saved is lost" : root.told
  }

  Row {
    anchors.horizontalCenter: parent.horizontalCenter
    anchors.top: lost.visible ? lost.bottom : middle.bottom
    anchors.topMargin: root.size(11)
    spacing: root.size(22)
    visible: root.sure === ""

    Display {
      objectName: "layout"
      visible: text !== ""
      size: 11
      text: (root.layoutName || root.alphabet).toUpperCase()
      color: root.muted
    }

    Display {
      objectName: "caps"
      visible: root.capsLock && !root.blamed
      size: 11
      text: "CAPS LOCK"
      color: root.background

      Plate {}
    }
  }

  Body {
    id: hintLine

    objectName: "hint"
    anchors.horizontalCenter: parent.horizontalCenter
    anchors.bottom: parent.bottom
    anchors.bottomMargin: root.margin(44)
    width: Math.min(implicitWidth, parent.width - 2 * root.size(28))
    visible: !keys.visible || !keys.tight
    text: root.hint()
  }

  Keyboard {
    id: keys

    readonly property real taken: middle.ceiling + who.height + 3 * root.size(11) + root.tall(11)
    readonly property bool tight: hintLine.y - root.size(22) - taken < wholeHeight * root.textScale
    readonly property real foot: tight ? root.height - root.margin(44) : hintLine.y - root.size(22)

    objectName: "keys"
    anchors.horizontalCenter: parent.horizontalCenter
    y: foot - height
    visible: chosen.keyboard
    target: root.entry()
    ink: root.foreground
    paper: root.background
    panel: root.panel
    line: root.line
    family: root.displayFamily
    factor: Math.max(0.5, Math.min(root.textScale, (foot - taken) / wholeHeight, (root.width - 2 * root.size(8)) / wholeWidth))
    onTyped: root.edited()
    onEntered: target === typedName ? password.forceActiveFocus() : root.login()
  }

  Row {
    id: words

    anchors.right: parent.right
    anchors.top: parent.top
    anchors.rightMargin: root.margin(28) - root.size(8) - root.pixel(11) / 11
    anchors.topMargin: Math.floor(root.margin(28) - root.pixel(11) / 11 * 3 - (height - root.tall(11)) / 2)
    spacing: root.size(8)

    function shown() {
      return Array.from(children).filter(word => word.visible);
    }

    function step(from, delta) {
      const all = shown();
      const next = all[all.indexOf(from) + delta];
      if (next)
        next.forceActiveFocus();
      return next !== undefined;
    }

    Word {
      id: button

      objectName: "access"
      label: "Accessibility"
      open: access.open
      onHit: access.open ? access.close() : access.show(0)
      Keys.onDownPressed: access.show(0)
    }

    Word {
      label: "Sleep"
      action: "suspend"
      visible: sddm.canSuspend
    }

    Word {
      label: "Restart"
      action: "reboot"
      visible: sddm.canReboot
    }

    Word {
      label: "Shut down"
      action: "powerOff"
      visible: sddm.canPowerOff
    }
  }

  Rectangle {
    objectName: "tab"
    anchors.right: words.left
    anchors.rightMargin: root.size(4)
    anchors.verticalCenter: words.verticalCenter
    width: tab.width + 2 * root.size(4)
    height: Math.max(root.size(20), tab.height)
    visible: x >= root.size(4)
    color: "transparent"
    border.color: root.muted

    Display {
      id: tab

      anchors.centerIn: parent
      size: 11
      text: "TAB"
    }
  }

  FocusScope {
    id: access

    property bool open: false

    anchors.right: words.right
    anchors.top: words.bottom
    anchors.topMargin: root.size(8)
    width: Math.max(words.width, root.size(260))
    height: list.height + 4
    visible: open

    function show(at) {
      open = true;
      choices.itemAt(Math.min(at, choices.count - 1)).forceActiveFocus();
    }

    function close() {
      button.forceActiveFocus();
      open = false;
    }

    Rectangle {
      anchors.fill: parent
      color: root.background
      border.color: root.foreground
      border.width: 2
    }

    Column {
      id: list

      x: 2
      y: 2
      width: parent.width - 4

      Repeater {
        id: choices

        model: [["larger", "Larger text"], ["contrast", "High contrast"], ["keyboard", "On-screen keyboard"]]

        Rectangle {
          id: choice

          required property var modelData
          required property int index
          readonly property bool on: chosen[modelData[0]]
          readonly property color ink: activeFocus ? root.background : root.foreground

          objectName: modelData[0]
          width: list.width
          height: root.size(44)
          color: activeFocus ? root.foreground : over.containsMouse ? root.shade : root.background
          Keys.onUpPressed: index ? access.show(index - 1) : button.forceActiveFocus()
          Keys.onDownPressed: access.show(index + 1)
          Keys.onReturnPressed: event => event.isAutoRepeat || press()
          Keys.onEnterPressed: event => event.isAutoRepeat || press()
          Keys.onSpacePressed: event => event.isAutoRepeat || press()
          Keys.onEscapePressed: access.close()
          Keys.onTabPressed: words.step(button, 1) || root.back()
          Keys.onBacktabPressed: root.back()

          function press() {
            const name = modelData[0];
            chosen[name] = !chosen[name];
            if (!memory.item)
              return;
            memory.item[name] = chosen[name];
            memory.item.setValue(name, chosen[name]);
            memory.item.sync();
          }

          Rectangle {
            width: parent.width
            height: 1
            visible: choice.index > 0 && !choice.activeFocus
            color: root.line
          }

          Body {
            anchors.left: parent.left
            anchors.leftMargin: root.size(16)
            anchors.verticalCenter: parent.verticalCenter
            text: choice.modelData[1]
            color: choice.ink
          }

          Rectangle {
            anchors.right: turned.left
            anchors.rightMargin: root.size(8)
            anchors.verticalCenter: parent.verticalCenter
            width: root.size(8)
            height: root.size(8)
            color: choice.on ? choice.ink : "transparent"
            border.color: choice.ink
          }

          Display {
            id: turned

            anchors.right: parent.right
            anchors.rightMargin: root.size(16)
            anchors.verticalCenter: parent.verticalCenter
            width: root.pixel(11) / 11 * 21
            size: 11
            text: choice.on ? "ON" : "OFF"
            color: choice.ink
          }

          MouseArea {
            id: over

            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: {
              choice.forceActiveFocus();
              choice.press();
            }
          }
        }
      }

      Body {
        objectName: "notKept"
        width: parent.width
        padding: root.size(8)
        leftPadding: root.size(16)
        horizontalAlignment: Text.AlignLeft
        visible: !memory.item
        text: "Only until you log in"
      }
    }
  }
}
