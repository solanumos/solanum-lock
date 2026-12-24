import QtQuick

Rectangle {
  id: keys

  property Item target
  property color ink: "white"
  property color paper: "black"
  property color panel: "black"
  property color line: "white"
  property string family: "monospace"
  property real factor: 1
  property bool shifted: false
  property bool signs: false
  readonly property var letters: ["1234567890", "qwertyuiop", "asdfghjkl", "zxcvbnm"]
  readonly property var marks: ["1234567890", "!@#$%^&*()", "-_=+[]{};:`", "'\",.<>/?\\|~"]
  readonly property int unit: Math.round(48 * factor)
  readonly property int gap: Math.round(6 * factor)
  readonly property int wholeWidth: 12 * 48 + 13 * 6
  readonly property int wholeHeight: 5 * 48 + 6 * 6

  signal typed
  signal entered

  function type(text) {
    target.forceActiveFocus();
    target.insert(target.cursorPosition, shifted ? text.toUpperCase() : text);
    shifted = false;
    typed();
  }

  function erase() {
    target.forceActiveFocus();
    if (target.cursorPosition > 0)
      target.remove(target.cursorPosition - 1, target.cursorPosition);
    typed();
  }

  function enter() {
    entered();
  }

  implicitWidth: rows.implicitWidth + 2 * gap
  implicitHeight: rows.implicitHeight + 2 * gap
  color: paper
  border.color: line

  component Key: Rectangle {
    id: key

    property string label
    property int size: 22
    property real span: 1
    property bool lit: false

    signal hit

    width: keys.unit * span + (Math.ceil(span) - 1) * keys.gap
    height: keys.unit
    color: area.pressed || lit ? keys.ink : keys.panel
    border.color: keys.line

    Text {
      anchors.centerIn: parent
      text: key.label
      color: area.pressed || key.lit ? keys.paper : keys.ink
      font.family: keys.family
      font.pixelSize: Math.max(1, Math.round(key.size * keys.factor / 11)) * 11
      font.hintingPreference: Font.PreferFullHinting
      renderType: Text.NativeRendering
      antialiasing: false
    }

    MouseArea {
      id: area

      anchors.fill: parent
      cursorShape: Qt.PointingHandCursor
      onClicked: key.hit()
    }
  }

  Column {
    id: rows

    anchors.centerIn: parent
    spacing: keys.gap

    Repeater {
      model: keys.signs ? keys.marks : keys.letters

      Row {
        required property string modelData

        anchors.horizontalCenter: parent.horizontalCenter
        spacing: keys.gap

        Repeater {
          model: parent.modelData.split("")

          Key {
            required property string modelData

            label: keys.shifted ? modelData.toUpperCase() : modelData
            onHit: keys.type(modelData)
          }
        }
      }
    }

    Row {
      anchors.horizontalCenter: parent.horizontalCenter
      spacing: keys.gap

      Key {
        label: "SHIFT"
        size: 11
        span: 2
        lit: keys.shifted
        visible: !keys.signs
        onHit: keys.shifted = !keys.shifted
      }

      Key {
        label: keys.signs ? "abc" : "?123"
        size: 11
        span: 2
        onHit: keys.signs = !keys.signs
      }

      Key {
        label: "SPACE"
        size: 11
        span: 4
        onHit: keys.type(" ")
      }

      Key {
        label: "DELETE"
        size: 11
        span: 2
        onHit: keys.erase()
      }

      Key {
        label: "ENTER"
        size: 11
        span: 2
        onHit: keys.enter()
      }
    }
  }
}
