#include "incubation.h"

#include <QtCore/QCoreApplication>
#include <QtCore/QEvent>
#include <QtCore/QHash>
#include <QtCore/QList>
#include <QtCore/QPointer>
#include <QtCore/QtGlobal>
#include <QtQml/QQmlEngine>
#include <QtQml/qqml.h>
#include <QtQml/QQmlIncubationController>
#include <QtQml/QQmlListReference>
#include <QtQuick/QQuickItem>

#include <utility>

namespace kourier {
namespace {

// One slice of incubation and how many slices a finish takes at most (2 s: an incubation that
// keeps starting new ones must not hang the deletion for ever; it is logged).
constexpr int kSliceMs = 10;
constexpr int kSlices = 200;

void finishAll(QQmlEngine* engine)
{
    QQmlIncubationController* controller = engine->incubationController();
    if (controller == nullptr) {
        return; // without a controller every incubation is synchronous: none waits
    }
    for (int i = 0; i < kSlices && controller->incubatingObjectCount() > 0; ++i) {
        controller->incubateFor(kSliceMs);
    }
    if (controller->incubatingObjectCount() > 0) {
        qWarning("incubation: %d objects still incubating before a deletion", controller->incubatingObjectCount());
    }
}

bool pending(QQmlEngine* engine)
{
    QQmlIncubationController* controller = engine->incubationController();
    return controller != nullptr && controller->incubatingObjectCount() > 0;
}

// A Kirigami toolbar button whose menu is still being made: it has Kirigami's `menuComponent`
// and `menuActions`, entries to show, and no `menu` yet (`PrivateActionToolButton.qml`; known by
// its properties, so a type derived from it, such as the drawer's handle, counts too).
bool waitsForItsMenu(QObject* object)
{
    const QMetaObject* meta = object->metaObject();
    if (meta->indexOfProperty("menuComponent") < 0 || meta->indexOfProperty("menuActions") < 0
        || meta->indexOfProperty("menu") < 0) {
        return false;
    }
    if (object->property("menu").value<QObject*>() != nullptr) {
        return false;
    }
    const QQmlListReference actions(object, "menuActions");
    return actions.isValid() && actions.count() > 0;
}

// `object` or anything under it (its child items, or for an object that is no item its
// children) is such a button.
bool holdsAMenuInTheMaking(QObject* object)
{
    if (waitsForItsMenu(object)) {
        return true;
    }
    if (auto* item = qobject_cast<QQuickItem*>(object)) {
        const QList<QQuickItem*> children = item->childItems();
        for (QQuickItem* child : children) {
            if (holdsAMenuInTheMaking(child)) {
                return true;
            }
        }
        return false;
    }
    const QObjectList children = object->children();
    for (QObject* child : children) {
        if (holdsAMenuInTheMaking(child)) {
            return true;
        }
    }
    return false;
}

// Sees every event of the Qt thread and acts on a deferred deletion only: when an engine it knows
// has an incubation pending AND the object that goes holds a toolbar button whose menu waits.
// Not every deletion: an incubation whose own model item is already gone (a `PathView` delegate of
// Kirigami Add-ons' date picker) is cancelled by Qt in silence, and finishing it here printed
// "Object or context destroyed during incubation".
class FinishBeforeDelete final : public QObject {
public:
    using QObject::QObject;

    void add(QQmlEngine* engine)
    {
        for (const auto& known : std::as_const(engines)) {
            if (known == engine) {
                return;
            }
        }
        engines.append(QPointer<QQmlEngine>(engine));
    }

protected:
    bool eventFilter(QObject* watched, QEvent* event) override
    {
        if (event->type() != QEvent::DeferredDelete) {
            return QObject::eventFilter(watched, event);
        }
        bool checked = false;
        bool menu = false;
        for (const auto& engine : std::as_const(engines)) {
            if (engine.isNull() || !pending(engine.data())) {
                continue;
            }
            if (!checked) {
                menu = holdsAMenuInTheMaking(watched);
                checked = true;
            }
            if (menu) {
                finishAll(engine.data());
            }
        }
        return QObject::eventFilter(watched, event);
    }

private:
    QList<QPointer<QQmlEngine>> engines;
};

FinishBeforeDelete* g_filter = nullptr;

// A controller that never asks for incubation by itself (the base class does nothing on a
// change of the count): what a hold puts on the engine.
class HeldController final : public QQmlIncubationController { };

struct Hold {
    QQmlIncubationController* before = nullptr;
    HeldController* held = nullptr;
};

QHash<QQmlEngine*, Hold>& holds()
{
    static QHash<QQmlEngine*, Hold> map;
    return map;
}

} // namespace

void finishIncubationBeforeDeletes(QQmlApplicationEngine& engine)
{
    QCoreApplication* app = QCoreApplication::instance();
    if (app == nullptr) {
        return;
    }
    if (g_filter == nullptr) {
        g_filter = new FinishBeforeDelete(app);
        app->installEventFilter(g_filter);
    }
    g_filter->add(&engine);
}

bool holdIncubation(QObject* any, bool hold)
{
    QQmlEngine* engine = any == nullptr ? nullptr : qmlEngine(any);
    if (engine == nullptr) {
        return false;
    }
    auto& map = holds();
    if (hold) {
        if (!map.contains(engine)) {
            Hold h;
            h.before = engine->incubationController();
            h.held = new HeldController();
            engine->setIncubationController(h.held);
            map.insert(engine, h);
        }
        return true;
    }
    if (!map.contains(engine)) {
        return false;
    }
    const Hold h = map.take(engine);
    // The held controller's pending incubations stay the engine's; the old controller takes them
    // over, and they are finished here, at once.
    engine->setIncubationController(h.before);
    delete h.held;
    finishAll(engine);
    return true;
}

} // namespace kourier
