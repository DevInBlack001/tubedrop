import QtQuick
import Quickshell
import Quickshell.Io
import qs.Commons
import qs.Commons as Commons
import qs.Ui
import "Model.js" as Model

// tubedrop in the bar: a download glyph with the active count. The popup lists
// up to 10 downloads from `tubedrop status --json`. The daemon does the work;
// this widget only reads and never starts it.
BarWidget {
  id: root
  moduleName: "devinblack001.tubedrop"
  implicitWidth: button.implicitWidth
  implicitHeight: button.implicitHeight

  Translations { id: strings; directory: Qt.resolvedUrl("i18n") }

  // TUBEDROP_BIN overrides; otherwise the `bin/tubedrop` link made by install.sh.
  readonly property string binary: {
    var e = Quickshell.env("TUBEDROP_BIN")
    if (e && e.charAt(0) === "/") return e
    return String(Qt.resolvedUrl("bin/tubedrop")).replace(/^file:\/\//, "")
  }

  property var status: ({ active: 0, jobs: [] })
  property bool missing: false
  property bool popupOpen: false
  function close() { popupOpen = false }

  function openTui() {
    var term = Quickshell.env("TUBEDROP_TERMINAL") || "xdg-terminal-exec"
    var cmd = term.split(" ").filter(function(p) { return p.length > 0 })
    cmd.push(root.binary)
    Quickshell.execDetached(cmd)
    root.close()
  }

  Process {
    id: poll
    command: [root.binary, "status", "--json"]
    stdout: StdioCollector {
      waitForEnd: true
      onStreamFinished: {
        var s = Model.parseStatus(text)
        if (s) { root.status = s; root.missing = false } else { root.missing = true }
      }
    }
  }

  // Fast while something downloads or the popup is open, slow when idle.
  Timer {
    interval: (root.status.active > 0 || root.popupOpen) ? 2000 : 15000
    running: true
    repeat: true
    triggeredOnStart: true
    onTriggered: if (!poll.running) poll.running = true
  }

  WidgetButton {
    id: button
    anchors.fill: parent
    bar: root.bar
    text: root.status.active > 0 ? "\u{F01DA} " + root.status.active : "\u{F01DA}"
    active: root.missing
    tooltipText: root.missing ? strings.t("tooltip.missing")
      : root.status.active > 0 ? strings.tn("tooltip.active", root.status.active).arg(Commons.I18n.formatNumber(root.status.active))
      : strings.t("tooltip.idle")
    onPressed: function(mouseButton) {
      if (mouseButton === Qt.RightButton) { root.openTui() } else { root.popupOpen = !root.popupOpen }
    }
  }

  PopupCard {
    id: popup
    anchorItem: root
    bar: root.bar
    owner: root
    open: root.popupOpen
    contentWidth: popup.fittedContentWidth(Style.space(360))
    contentHeight: popup.fittedContentHeight(column.implicitHeight)

    Column {
      id: column
      width: parent.width
      spacing: Style.space(8)

      Row {
        width: parent.width
        Text {
          width: parent.width - speedText.implicitWidth
          textFormat: Text.PlainText
          text: strings.t("popup.title")
          color: Commons.Color.popups.text
          font.family: Style.font.family
          font.pixelSize: Style.font.subtitle
          font.bold: true
        }
        Text {
          id: speedText
          textFormat: Text.PlainText
          text: Model.formatSpeed(Model.totalSpeed(root.status.jobs))
          color: Commons.Color.popups.text
          opacity: 0.7
          font.family: Style.font.family
          font.pixelSize: Style.font.body
        }
      }

      Text {
        visible: root.missing || root.status.jobs.length === 0
        width: parent.width
        wrapMode: Text.WordWrap
        textFormat: Text.PlainText
        text: root.missing ? strings.t("popup.missing") : strings.t("popup.empty")
        color: Commons.Color.popups.text
        opacity: 0.7
        font.family: Style.font.family
        font.pixelSize: Style.font.body
      }

      Repeater {
        model: root.status.jobs
        delegate: Column {
          width: column.width
          spacing: Style.space(3)

          Text {
            width: parent.width
            elide: Text.ElideRight
            maximumLineCount: 1
            textFormat: Text.PlainText
            text: modelData.title
            color: Commons.Color.popups.text
            font.family: Style.font.family
            font.pixelSize: Style.font.body
          }
          Rectangle {
            width: parent.width
            height: Style.space(4)
            radius: height / 2
            color: Qt.rgba(Commons.Color.popups.text.r, Commons.Color.popups.text.g, Commons.Color.popups.text.b, 0.15)
            Rectangle {
              width: parent.width * modelData.percent / 100
              height: parent.height
              radius: parent.radius
              color: modelData.state === "paused" ? Commons.Color.warning : Commons.Color.accent
              Behavior on width { NumberAnimation { duration: Style.duration(180); easing.type: Easing.OutCubic } }
            }
          }
          Text {
            width: parent.width
            textFormat: Text.PlainText
            text: modelData.state === "running"
              ? [Math.round(modelData.percent) + "%", Model.formatSpeed(modelData.speed), Model.formatEta(modelData.eta)].filter(function(s) { return s.length > 0 }).join("  ")
              : strings.t("state." + modelData.state)
            color: Commons.Color.popups.text
            opacity: 0.6
            font.family: Style.font.family
            font.pixelSize: Style.font.body - 1
          }
        }
      }

      Text {
        visible: root.status.active > root.status.jobs.length
        width: parent.width
        textFormat: Text.PlainText
        text: strings.t("popup.more").arg(Commons.I18n.formatNumber(root.status.active - root.status.jobs.length))
        color: Commons.Color.popups.text
        opacity: 0.6
        font.family: Style.font.family
        font.pixelSize: Style.font.body - 1
      }

      Text {
        width: parent.width
        textFormat: Text.PlainText
        text: strings.t("action.open")
        color: Commons.Color.accent
        font.family: Style.font.family
        font.pixelSize: Style.font.body
        font.bold: true
        MouseArea {
          anchors.fill: parent
          cursorShape: Qt.PointingHandCursor
          onClicked: root.openTui()
        }
      }
    }
  }
}
