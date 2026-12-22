import QtQuick
import QtQuick.Controls

Rectangle {
  id: root

  readonly property bool contrast: chosen.contrast
  readonly property real textScale: chosen.larger ? 1.5 : 1
  readonly property real snug: Math.min(1, height / 720)
  readonly property color background: config.background || "#000000"
  readonly property color foreground: config.foreground || "#FFFFFF"
  readonly property color muted: contrast ? root.foreground : config.muted || "#A3A3A3"
  readonly property color panel: contrast ? root.background : config.panel || "#0E0E0E"
  readonly property color line: contrast ? root.foreground : config.line || "#2E2E2E"
  readonly property string fontFamily: config.body || "IBM Plex Sans"
  readonly property string codeFamily: config.code || "JetBrains Mono"
  readonly property string displayFamily: config.display || "Departure Mono"
  readonly property string timeFormat: config.clock === "12h" ? "h:mm AP" : "HH:mm"
  property int userIndex: userModel.lastIndex >= 0 ? userModel.lastIndex : 0
  readonly property var currentUser: users.count > 0 ? users.itemAt(Math.min(userIndex, users.count - 1)) : null
  readonly property bool typed: config.login === "name"
  readonly property string userName: typed ? typedName.text.trim() : currentUser ? currentUser.login : userModel.lastUser
  property int solanumSession: -1
  readonly property int sessionIndex: !userModel.lastUser && solanumSession >= 0 ? solanumSession : Math.max(sessionModel.lastIndex, 0)
  readonly property var layout: keyboard.layouts && keyboard.currentLayout >= 0 && keyboard.currentLayout < keyboard.layouts.length ? keyboard.layouts[keyboard.currentLayout] : null
  readonly property string layoutName: layout ? layout.longName || layout.shortName : ""
  property bool failed: false
  property date now: new Date()

  width: 1920
  height: 1080
  color: root.background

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
    return held && root.contrast ? 4 : 2;
  }

  function hint() {
    if (access.focused)
      return "Enter to turn it on or off  ·  Up and Down to move  ·  Esc to close";
    if (button.activeFocus)
      return "Enter for larger text, high contrast or a keyboard  ·  Tab to go on";
    if (typedName.activeFocus)
      return "Enter or Tab for the password";
    if (!password.activeFocus)
      return "Enter to press  ·  Left and Right to move  ·  Tab to go back";
    return (typed ? "Shift+Tab for the name  ·  " : users.count > 1 ? "F1 for the next account  ·  " : "") + "Tab for accessibility, sleep, restart or shut down";
  }

  function login() {
    root.edited();
    sddm.login(root.userName, password.text, root.sessionIndex);
  }

  function edited() {
    failed = false;
  }

  function nextUser() {
    if (typed || users.count < 2)
      return;
    userIndex = (Math.min(userIndex, users.count - 1) + 1) % users.count;
    password.text = "";
    root.edited();
    password.forceActiveFocus();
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

    function onLoginFailed() {
      root.failed = true;
      password.text = "";
      password.forceActiveFocus();
    }
  }

  Timer {
    interval: 1000
    running: true
    repeat: true
    onTriggered: root.now = new Date()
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

  Column {
    id: middle

    readonly property real ceiling: power.y + power.height + root.size(11)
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

      Display {
        id: clock

        objectName: "clock"
        anchors.horizontalCenter: parent.horizontalCenter
        visible: middle.timed
        text: Qt.formatTime(root.now, root.timeFormat)
        font.pixelSize: middle.clockSize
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
        visible: !root.typed
        text: root.currentUser ? root.currentUser.shown : root.userName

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
        border.color: typedName.activeFocus ? root.foreground : root.line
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
          onTextEdited: root.edited()
          onAccepted: password.forceActiveFocus()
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
        border.color: password.activeFocus ? root.foreground : root.line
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
          onTextEdited: root.edited()
          onAccepted: root.login()
          Keys.onEscapePressed: {
            text = "";
            root.edited();
          }
          Keys.onTabPressed: button.forceActiveFocus()
          Keys.onBacktabPressed: root.typed ? typedName.forceActiveFocus() : power.step(actions.count, -1)
        }

        Row {
          objectName: "dots"
          anchors.left: parent.left
          anchors.leftMargin: root.size(11)
          anchors.verticalCenter: parent.verticalCenter
          spacing: root.size(8)

          Repeater {
            model: Math.max(0, Math.min(password.length, Math.floor((field.width - root.size(22)) / root.size(16))))

            Rectangle {
              width: root.size(8)
              height: root.size(8)
              color: root.foreground
            }
          }
        }
      }

      Body {
        objectName: "said"
        anchors.horizontalCenter: parent.horizontalCenter
        width: Math.min(implicitWidth, root.width - 2 * root.size(28))
        text: root.failed ? "That password isn't right" : password.length ? " " : "Type your password, then press Enter"
        color: root.failed ? root.background : root.muted

        Plate {
          visible: root.failed
        }
      }
    }
  }

  Row {
    anchors.horizontalCenter: parent.horizontalCenter
    anchors.top: middle.bottom
    anchors.topMargin: root.size(11)
    spacing: root.size(22)

    Display {
      objectName: "layout"
      visible: text !== ""
      size: 11
      text: root.layoutName.toUpperCase()
      color: root.muted
    }

    Display {
      objectName: "caps"
      visible: keyboard.capsLock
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
    readonly property bool tight: hintLine.y - root.size(22) - button.height - taken < wholeHeight * root.textScale
    readonly property real foot: (tight ? root.height - root.margin(44) : hintLine.y - root.size(22)) - button.height

    objectName: "keys"
    anchors.horizontalCenter: parent.horizontalCenter
    y: foot - height
    visible: chosen.keyboard
    target: password
    ink: root.foreground
    paper: root.background
    panel: root.panel
    line: root.line
    family: root.displayFamily
    factor: Math.max(0.5, Math.min(root.textScale, (foot - taken) / wholeHeight, (root.width - 2 * root.size(8)) / wholeWidth))
    onTyped: root.edited()
    onEntered: root.login()
  }

  Row {
    id: power

    anchors.right: parent.right
    anchors.top: parent.top
    anchors.rightMargin: root.size(26)
    anchors.topMargin: root.size(22)
    spacing: root.size(15)

    function step(from, delta) {
      for (let at = from + delta; at >= 0 && at < actions.count; at += delta) {
        if (actions.itemAt(at).visible) {
          actions.itemAt(at).forceActiveFocus();
          return;
        }
      }
    }

    Repeater {
      id: actions

      model: [[sddm.canSuspend, "suspend", "Sleep"], [sddm.canReboot, "reboot", "Restart"], [sddm.canPowerOff, "powerOff", "Shut down"]]

      Rectangle {
        id: action

        required property var modelData
        required property int index
        readonly property bool lit: activeFocus || hover.containsMouse

        visible: modelData[0]
        width: word.implicitWidth + root.size(22)
        height: word.implicitHeight + root.size(22)
        color: lit ? root.foreground : root.background
        border.color: root.foreground
        border.width: 2
        Keys.onLeftPressed: power.step(index, -1)
        Keys.onRightPressed: power.step(index, 1)
        Keys.onReturnPressed: press()
        Keys.onEnterPressed: press()
        Keys.onSpacePressed: press()
        Keys.onTabPressed: password.forceActiveFocus()
        Keys.onBacktabPressed: button.forceActiveFocus()
        Keys.onEscapePressed: password.forceActiveFocus()

        function press() {
          sddm[modelData[1]]();
        }

        Rectangle {
          x: 4
          y: 4
          z: -1
          width: parent.width
          height: parent.height
          visible: !action.lit
          color: root.foreground
        }

        Display {
          id: word

          anchors.centerIn: parent
          size: 11
          text: action.modelData[2].toUpperCase()
          color: action.lit ? root.background : root.foreground
        }

        MouseArea {
          id: hover

          anchors.fill: parent
          hoverEnabled: true
          cursorShape: Qt.PointingHandCursor
          onClicked: action.press()
        }
      }
    }
  }

  Column {
    id: access

    property bool open: false
    readonly property bool focused: panel.activeFocus

    anchors.left: parent.left
    anchors.bottom: hintLine.top
    anchors.leftMargin: 32
    anchors.bottomMargin: 8
    spacing: 8

    function show(at) {
      const shown = Math.max(0, Math.min(at, choices.count - 1));
      choices.itemAt(shown).forceActiveFocus();
    }

    function close() {
      open = false;
      button.forceActiveFocus();
    }

    FocusScope {
      id: panel

      visible: access.open
      width: list.width
      height: list.height

      Column {
        id: list

        spacing: 8

        Repeater {
          id: choices

          model: [["larger", "Larger text"], ["contrast", "High contrast"], ["keyboard", "Keyboard"]]

          Rectangle {
            id: choice

            required property var modelData
            required property int index
            readonly property bool on: chosen[modelData[0]]

            objectName: modelData[0]
            width: Math.min(root.size(260), (root.width - root.size(320)) / 2 - 48)
            height: root.size(44)
            color: on ? root.foreground : root.background
            border.color: root.foreground
            border.width: activeFocus ? 2 : 0
            Keys.onUpPressed: access.show(index - 1)
            Keys.onDownPressed: index === choices.count - 1 ? button.forceActiveFocus() : access.show(index + 1)
            Keys.onReturnPressed: press()
            Keys.onEnterPressed: press()
            Keys.onSpacePressed: press()
            Keys.onEscapePressed: access.close()
            Keys.onTabPressed: power.step(-1, 1)
            Keys.onBacktabPressed: password.forceActiveFocus()

            function press() {
              const name = modelData[0];
              chosen[name] = !chosen[name];
              if (!memory.item)
                return;
              memory.item[name] = chosen[name];
              memory.item.setValue(name, chosen[name]);
              memory.item.sync();
            }

            Body {
              anchors.left: parent.left
              anchors.leftMargin: 16
              anchors.verticalCenter: parent.verticalCenter
              text: choice.modelData[1]
              color: choice.on ? root.background : root.foreground
            }

            Body {
              anchors.right: parent.right
              anchors.rightMargin: 16
              anchors.verticalCenter: parent.verticalCenter
              text: choice.on ? "On" : "Off"
              color: choice.on ? root.background : root.foreground
              font.pixelSize: root.size(14)
            }

            MouseArea {
              anchors.fill: parent
              hoverEnabled: true
              cursorShape: Qt.PointingHandCursor
              onClicked: choice.press()
            }
          }
        }

        Body {
          objectName: "notKept"
          visible: !memory.item
          text: "Only until you log in"
          font.pixelSize: root.size(14)
        }
      }
    }

    Rectangle {
      id: button

      readonly property bool lit: activeFocus || hovered.containsMouse || access.open

      objectName: "access"
      width: label.implicitWidth + root.size(22)
      height: label.implicitHeight + root.size(22)
      color: lit ? root.foreground : root.background
      border.color: root.foreground
      border.width: 2
      Keys.onReturnPressed: press()
      Keys.onEnterPressed: press()
      Keys.onSpacePressed: press()
      Keys.onUpPressed: access.open ? access.show(choices.count - 1) : press()
      Keys.onTabPressed: power.step(-1, 1)
      Keys.onBacktabPressed: password.forceActiveFocus()
      Keys.onEscapePressed: access.open ? access.close() : password.forceActiveFocus()

      function press() {
        access.open = !access.open;
        if (access.open)
          access.show(0);
      }

      Rectangle {
        x: 4
        y: 4
        z: -1
        width: parent.width
        height: parent.height
        visible: !button.lit
        color: root.foreground
      }

      Display {
        id: label

        anchors.centerIn: parent
        size: 11
        text: "ACCESSIBILITY"
        color: button.lit ? root.background : root.foreground
      }

      MouseArea {
        id: hovered

        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onClicked: button.press()
      }
    }
  }
}
