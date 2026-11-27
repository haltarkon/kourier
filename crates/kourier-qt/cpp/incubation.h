// The QML engine's asynchronous object creation (incubation) against deletions.
//
// Kirigami's toolbar buttons (`PrivateActionToolButton.qml`, Kirigami 6.31 and its master of
// 2026-11-19) make their menus with `menuComponent.incubateObject(control, { actions:
// menuActions })`: the incubation keeps a reference to the button's own `list` property among
// its initial properties, and nothing cancels it when the button goes. A toolbar deleted while
// such an incubation waited (a group closed right after it opened: `tabs_win_ui` `close` under
// load) crashed the app when the incubation ran (SIGSEGV in `QV4::QmlListWrapper::toVariant`
// under `QQmlIncubatorPrivate::incubate`). No logic beyond Qt calls lives here.
#pragma once

#include <QtCore/QObject>
#include <QtQml/QQmlApplicationEngine>

namespace kourier {

// Makes the process finish every pending incubation of `engine` before a deferred deletion
// (`deleteLater`, QML's `destroy()`, a delegate a view lets go) of an object that holds a Kirigami
// toolbar button whose menu is still being made, so that incubation never outlives its button.
// One application event filter per process, which knows every engine passed here; it looks at
// the deleted object only while an incubation is pending.
void finishIncubationBeforeDeletes(QQmlApplicationEngine& engine);

// Tests: while `hold` is true the engine of `any` (an object QML made) incubates nothing by
// itself, so an incubation stays pending; a release finishes every pending incubation at once
// and gives the engine its controller back. Returns false when `any` has no engine or nothing
// is held (a release without a hold).
bool holdIncubation(QObject* any, bool hold);

} // namespace kourier
