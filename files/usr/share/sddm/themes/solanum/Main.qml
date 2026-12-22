import QtQuick
import QtQuick.Controls

Rectangle {
  id: root

  readonly property bool contrast: chosen.contrast
  readonly property real textScale: chosen.larger ? 1.5 : 1
  readonly property real keyScale: Math.max(0.5, Math.min(textScale, (height - size(320)) / 276))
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

  function edge(held) {
    return held && root.contrast ? 4 : 2;
  }

  function hint() {
    if (access.focused)
      return "Enter to turn it on or off · Up and Down to move · Esc to close";
    if (button.activeFocus)
      return "Enter for larger text, high contrast or a keyboard · Tab to go on";
    if (typedName.activeFocus)
      return "Enter or Tab for the password";
    if (!password.activeFocus)
      return "Enter to press · Left and Right to move · Tab to go back";
    return (typed ? "Shift+Tab for the name · " : users.count > 1 ? "F1 for the next account · " : "") + "Tab for accessibility, sleep, restart or shut down";
  }

  function login() {
    failed = false;
    sddm.login(root.userName, password.text, root.sessionIndex);
  }

  function nextUser() {
    if (typed || users.count < 2)
      return;
    userIndex = (Math.min(userIndex, users.count - 1) + 1) % users.count;
    failed = false;
    password.text = "";
    password.forceActiveFocus();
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

    readonly property real ceiling: power.y + power.height + root.size(22)
    readonly property real floor: hintLine.y - root.size(11)
    readonly property real room: floor - ceiling - date.height - rest.height - 2 * spacing
    readonly property int clockSize: Math.max(11, Math.min(root.pixel(88), Math.floor(room / 1.4 / 11) * 11))

    objectName: "middle"
    anchors.horizontalCenter: parent.horizontalCenter
    y: keys.visible ? Math.max(ceiling, keys.y - height - root.size(22)) : Math.max(ceiling, Math.min((parent.height - height) / 2, floor - height))
    spacing: root.size(11)

    Text {
      objectName: "clock"
      anchors.horizontalCenter: parent.horizontalCenter
      visible: !keys.visible && middle.room >= 44
      text: Qt.formatTime(root.now, root.timeFormat)
      color: root.foreground
      font.family: root.displayFamily
      font.pixelSize: middle.clockSize
      renderType: Text.NativeRendering
      antialiasing: false
    }

    Text {
      id: date

      anchors.horizontalCenter: parent.horizontalCenter
      visible: !keys.visible
      text: Qt.formatDate(root.now, "dddd d MMMM")
      color: root.muted
      font.family: root.displayFamily
      font.pixelSize: root.pixel(22)
      renderType: Text.NativeRendering
      antialiasing: false
    }

    Column {
      id: rest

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

      Text {
        anchors.horizontalCenter: parent.horizontalCenter
        visible: !root.typed
        text: root.currentUser ? root.currentUser.shown : root.userName
        color: root.foreground
        font.family: root.displayFamily
        font.pixelSize: root.pixel(22)
        renderType: Text.NativeRendering
        antialiasing: false

        Text {
          anchors.left: parent.right
          anchors.leftMargin: root.size(22)
          anchors.baseline: parent.baseline
          visible: users.count > 1
          text: Math.min(root.userIndex, users.count - 1) + 1 + " of " + users.count
          color: root.muted
          font.family: root.fontFamily
          font.pixelSize: root.size(16)
          renderType: Text.NativeRendering
        }

        MouseArea {
          anchors.fill: parent
          enabled: users.count > 1
          cursorShape: Qt.PointingHandCursor
          onClicked: root.nextUser()
        }
      }

      Item {
        width: 1
        height: root.size(11)
        visible: !keys.visible
      }

      Rectangle {
        anchors.horizontalCenter: parent.horizontalCenter
        visible: root.typed
        width: root.size(352)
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
          onTextEdited: root.failed = false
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
        width: root.size(352)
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
          onTextEdited: root.failed = false
          onAccepted: root.login()
          Keys.onEscapePressed: text = ""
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
            model: Math.min(password.length, Math.floor((field.width - root.size(22)) / root.size(16)))

            Rectangle {
              width: root.size(8)
              height: root.size(8)
              color: root.foreground
            }
          }
        }
      }

      Rectangle {
        anchors.horizontalCenter: parent.horizontalCenter
        width: said.width + root.size(11)
        height: said.height
        color: root.failed ? root.foreground : "transparent"

        Text {
          id: said

          objectName: "said"
          anchors.centerIn: parent
          width: Math.min(implicitWidth, root.size(352))
          horizontalAlignment: Text.AlignHCenter
          wrapMode: Text.WordWrap
          text: root.failed ? "That password isn't right" : password.length ? " " : "Type your password, then press Enter"
          color: root.failed ? root.background : root.muted
          font.family: root.fontFamily
          font.pixelSize: root.size(16)
          renderType: Text.NativeRendering
        }
      }

      Row {
        anchors.horizontalCenter: parent.horizontalCenter
        spacing: root.size(22)

        Text {
          objectName: "layout"
          text: root.layoutName.toUpperCase() || " "
          color: root.muted
          font.family: root.displayFamily
          font.pixelSize: root.pixel(11)
          renderType: Text.NativeRendering
          antialiasing: false
        }

        Rectangle {
          visible: keyboard.capsLock
          width: caps.width + root.size(11)
          height: caps.height
          color: root.foreground

          Text {
            id: caps

            anchors.centerIn: parent
            text: "CAPS LOCK"
            color: root.background
            font.family: root.displayFamily
            font.pixelSize: root.pixel(11)
            renderType: Text.NativeRendering
            antialiasing: false
          }
        }
      }
    }
  }

  Text {
    id: hintLine

    objectName: "hint"
    anchors.horizontalCenter: parent.horizontalCenter
    anchors.bottom: parent.bottom
    anchors.bottomMargin: 16
    width: Math.min(implicitWidth, parent.width - 64)
    horizontalAlignment: Text.AlignHCenter
    wrapMode: Text.WordWrap
    text: root.hint()
    color: root.muted
    font.family: root.fontFamily
    font.pixelSize: root.size(14)
    renderType: Text.NativeRendering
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

        Text {
          id: word

          anchors.centerIn: parent
          text: action.modelData[2].toUpperCase()
          color: action.lit ? root.background : root.foreground
          font.family: root.displayFamily
          font.pixelSize: root.pixel(11)
          renderType: Text.NativeRendering
          antialiasing: false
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

  Keyboard {
    id: keys

    objectName: "keys"
    anchors.horizontalCenter: parent.horizontalCenter
    anchors.bottom: hintLine.top
    anchors.bottomMargin: button.height + root.size(22)
    visible: chosen.keyboard
    target: password
    ink: root.foreground
    paper: root.background
    panel: root.panel
    line: root.line
    family: root.displayFamily
    factor: root.keyScale
    onTyped: root.failed = false
    onEntered: root.login()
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

            Text {
              anchors.left: parent.left
              anchors.leftMargin: 16
              anchors.verticalCenter: parent.verticalCenter
              text: choice.modelData[1]
              color: choice.on ? root.background : root.foreground
              font.family: root.fontFamily
              font.pixelSize: root.size(16)
              renderType: Text.NativeRendering
            }

            Text {
              anchors.right: parent.right
              anchors.rightMargin: 16
              anchors.verticalCenter: parent.verticalCenter
              text: choice.on ? "On" : "Off"
              color: choice.on ? root.background : root.foreground
              font.family: root.fontFamily
              font.pixelSize: root.size(14)
              renderType: Text.NativeRendering
            }

            MouseArea {
              anchors.fill: parent
              hoverEnabled: true
              cursorShape: Qt.PointingHandCursor
              onClicked: choice.press()
            }
          }
        }

        Text {
          objectName: "notKept"
          visible: !memory.item
          text: "Only until you log in"
          color: root.muted
          font.family: root.fontFamily
          font.pixelSize: root.size(14)
          renderType: Text.NativeRendering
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

      Text {
        id: label

        anchors.centerIn: parent
        text: "ACCESSIBILITY"
        color: button.lit ? root.background : root.foreground
        font.family: root.displayFamily
        font.pixelSize: root.pixel(11)
        renderType: Text.NativeRendering
        antialiasing: false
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
