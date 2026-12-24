#include "presentation/sessions/SessionCatalogModel.hpp"

#include "runtime/CommandSink.hpp"

#include <QJsonArray>
#include <QTimer>
#include <algorithm>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {
QString idOf(const QJsonValue& value)
{
    return value.isString() ? value.toString() : value["id"_L1].toString();
}

/// Those of a list that `ids` names, in that order, in the places that they had.
QJsonArray inOrder(QJsonArray list, const QStringList& ids)
{
    QJsonArray moved;
    for (const auto& id : ids) {
        if (const auto found = std::ranges::find(std::as_const(list), id, idOf); found != std::as_const(list).cend())
            moved.append(*found);
    }
    for (auto entry : list) {
        if (ids.contains(idOf(entry)))
            entry = moved.takeAt(0);
    }
    return list;
}

/// The list with these folders of a computer, or these sessions of a folder, in this order.
QJsonArray rearranged(QJsonArray computers, const QStringList& ids)
{
    for (auto entry : computers) {
        auto computer = entry.toObject();
        auto folders = inOrder(computer["folders"_L1].toArray(), ids);
        for (auto value : folders) {
            auto folder = value.toObject();
            folder["sessionIds"_L1] = inOrder(folder["sessionIds"_L1].toArray(), ids);
            value = folder;
        }
        computer["folders"_L1] = folders;
        entry = computer;
    }
    return computers;
}

/// Both stand in the same places of the lists, under the same name.
bool standsAlike(const Session& a, const Session& b)
{
    return a.id == b.id && a.name == b.name && a.projectId == b.projectId && a.ownerUserId == b.ownerUserId && a.isOwner == b.isOwner
        && a.hidden == b.hidden && a.closing() == b.closing();
}

/// The ids of the sessions under what `key` says of them. Those without one are left out.
QVariantMap grouped(const QList<Session>& sessions, auto key)
{
    QHash<QString, QStringList> groups;
    for (const auto& session : sessions) {
        if (const auto group = key(session); !group.isEmpty())
            groups[group].append(session.id);
    }
    QVariantMap ids;
    for (const auto& [group, members] : groups.asKeyValueRange())
        ids.insert(group, members);
    return ids;
}
}

bool SessionFacts::take(const QVariantMap& fields)
{
    return std::exchange(m_fields, fields) != fields;
}

SessionCatalogModel::SessionCatalogModel(CommandSink& commands, QObject* parent)
    : QObject(parent)
    , m_commands(commands)
{
    commands.hear("sessions.snapshot"_L1, this, [this](const QJsonObject& event) { receive(event); });
    commands.hear("session.file"_L1, this, [this](const QJsonObject& event) { receiveFile(event); });
    commands.hear("dosi.canvases"_L1, this, [this](const QJsonObject& event) {
        m_dosiCanvases.clear();
        for (const auto& entry : event["canvases"_L1].toArray())
            m_dosiCanvases.append(Session::read(entry.toObject()));
        tellViews();
        emit dosiCanvasesChanged();
    });
}

QVariantList SessionCatalogModel::computers() const
{
    if (m_shown)
        return *m_shown;
    m_shown.emplace();
    for (const auto& listed : m_computers) {
        auto computer = listed.toObject().toVariantMap();
        const auto device = computer.value(u"deviceId"_s).toString();
        QVariantList folders;
        for (const auto& entry : listed["folders"_L1].toArray()) {
            auto folder = entry.toObject().toVariantMap();
            if (device.isEmpty())
                folder.insert(u"directory"_s, withSlashes(folder.value(u"directory"_s).toString()));
            folders.append(folder);
        }
        if (device.isEmpty())
            computer.insert(u"title"_s, tr("This computer"));
        computer.insert({ { u"id"_s, device.isEmpty() ? u"local"_s : device }, { u"folders"_s, folders } });
        m_shown->append(computer);
    }
    return *m_shown;
}

QVariantMap SessionCatalogModel::folder(const QString& id) const
{
    for (const auto& computer : computers()) {
        for (const auto& entry : computer.toMap().value(u"folders"_s).toList()) {
            if (auto folder = entry.toMap(); folder.value(u"id"_s) == id) {
                folder.insert(u"device"_s, computer.toMap().value(u"deviceId"_s));
                return folder;
            }
        }
    }
    return {};
}

QStringList SessionCatalogModel::ids() const
{
    QStringList ids;
    for (const auto& computer : m_computers) {
        for (const auto& folder : computer["folders"_L1].toArray()) {
            for (const auto& id : folder["sessionIds"_L1].toArray())
                ids.append(id.toString());
        }
    }
    return ids;
}

QVariantMap SessionCatalogModel::ofProject() const
{
    return grouped(m_sessions, [](const Session& session) { return session.closing() ? QString {} : session.projectId; });
}

QVariantMap SessionCatalogModel::ofFriend() const
{
    return grouped(m_sessions,
        [](const Session& session) { return session.isOwner || session.hidden || session.closing() ? QString {} : session.ownerUserId; });
}

SessionFacts* SessionCatalogModel::of(const QString& id)
{
    auto*& facts = m_facts[id];
    if (!facts) {
        facts = new SessionFacts(this);
        if (const auto* found = session(id))
            facts->take(found->fields);
    }
    return facts;
}

int SessionCatalogModel::localCount() const
{
    return static_cast<int>(std::ranges::count_if(m_sessions, &Session::local));
}

QVariantList SessionCatalogModel::dosiCanvases() const
{
    QVariantList canvases;
    for (const auto& session : m_dosiCanvases)
        canvases.append(session.fields);
    return canvases;
}

const Session* SessionCatalogModel::dosiCanvas(const QString& device) const
{
    const Session* match = nullptr;
    for (const auto& session : m_dosiCanvases) {
        if (!session.dosi || !session.isOwner || session.local() != device.isEmpty()
            || (!device.isEmpty() && session.hostDeviceId != device))
            continue;
        if (match)
            return nullptr;
        match = &session;
    }
    return match;
}

QList<const Session*> SessionCatalogModel::canvasOwners() const
{
    QList<const Session*> owners;
    for (const auto* held : { &m_sessions, &m_dosiCanvases }) {
        for (const auto& session : *held)
            owners.append(&session);
    }
    return owners;
}

const Session* SessionCatalogModel::session(const QString& id) const
{
    for (const auto* held : { &m_sessions, &m_dosiCanvases }) {
        if (const auto found = std::ranges::find(*held, id, &Session::id); found != held->cend())
            return &*found;
    }
    return nullptr;
}

QString SessionCatalogModel::ownRestart(const QString& id) const
{
    const auto found = std::ranges::find_if(
        m_sessions, [&](const Session& session) { return session.restoredFrom == id && session.isOwner; });
    return found == m_sessions.cend() ? QString {} : found->id;
}

QStringList SessionCatalogModel::visible() const
{
    auto ids = m_views.keys();
    ids.sort();
    return ids;
}

void SessionCatalogModel::setVisible(const QString& id, bool visible)
{
    const auto views = m_views.value(id) + (visible ? 1 : -1);
    if (views > 0)
        m_views.insert(id, views);
    else
        m_views.remove(id);
    if (views == (visible ? 1 : 0))
        emit visibleChanged();
}

void SessionCatalogModel::receiveFile(const QJsonObject& event)
{
    const auto id = event["sessionId"_L1].toString();
    if (!session(id))
        return;
    const auto state = event["state"_L1].toString();
    if (state == "failed"_L1) {
        m_sending.remove(id);
        emit sendingChanged();
        emit sendFailed(id, event["message"_L1].toString());
        return;
    }
    const bool arrived = state == "sent"_L1;
    const auto total = event["total"_L1].toDouble();
    const auto sent = arrived ? total : event["sent"_L1].toDouble();
    const QVariantMap file { { u"name"_s, event["name"_L1].toString() },
        { u"fraction"_s, total > 0 ? std::min(1.0, sent / total) : 0.0 }, { u"arrived"_s, arrived } };
    m_sending.insert(id, file);
    emit sendingChanged();
    if (arrived) {
        QTimer::singleShot(2000, this, [this, id, file] {
            if (m_sending.value(id) == file && m_sending.remove(id) > 0)
                emit sendingChanged();
        });
    }
}

QVariantMap SessionCatalogModel::signNamed(const QString& form)
{
    return { { u"sign"_s, form }, { u"signLabel"_s, Session::signLabel(form) } };
}

QString SessionCatalogModel::folderName(const QString& path)
{
    return Session::folderName(path);
}

void SessionCatalogModel::receive(const QJsonObject& event)
{
    QList<Session> next;
    for (const auto& value : event["sessions"_L1].toArray()) {
        const auto entry = value.toObject();
        const auto* before = session(idOf(value));
        next.append(before && before->entry == entry ? *before : Session::read(entry));
    }
    auto computers = event["computers"_L1].toArray();
    if (!m_arrangement.isEmpty())
        computers = rearranged(computers, m_arrangement);
    QStringList attention;
    QStringList unseen;
    for (const auto& entry : std::as_const(next)) {
        if (entry.attention)
            attention.append(entry.id);
        if (entry.attention || entry.unread)
            unseen.append(entry.id);
    }
    const bool attentionMoved = attention != m_attention || unseen != m_unseen;
    const bool same = computers == m_computers && std::ranges::equal(m_sessions, next, standsAlike);
    const auto counted = m_sessions.size();
    m_sessions = std::move(next);
    m_computers = computers;
    m_complete = event["complete"_L1].toBool();
    if (!same) {
        m_shown.reset();
        emit arranged();
    }
    tellViews();
    if (attentionMoved) {
        m_attention = std::move(attention);
        m_unseen = std::move(unseen);
        emit attentionChanged();
    }
    if (m_sessions.size() != counted)
        emit countChanged();
    if (m_complete)
        setListed(true);
    emit received();
}

void SessionCatalogModel::arrange(const QString& folder, const QStringList& ids)
{
    arrange("session.arrange"_L1, { { u"folderId"_s, folder }, { u"sessionIds"_s, QJsonArray::fromStringList(ids) } }, ids);
}

void SessionCatalogModel::arrangeFolders(const QStringList& ids)
{
    arrange("session.arrangeFolders"_L1, { { u"folderIds"_s, QJsonArray::fromStringList(ids) } }, ids);
}

void SessionCatalogModel::arrange(QLatin1StringView operation, QJsonObject fields, const QStringList& ids)
{
    const auto before = m_computers;
    m_arrangement = ids;
    m_computers = rearranged(before, ids);
    m_shown.reset();
    emit arranged();
    m_commands.ask(operation, std::move(fields), this, [this, ids, before](const CommandSink::Answer& answer) {
        if (m_arrangement != ids)
            return;
        m_arrangement.clear();
        if (answer)
            return;
        m_computers = before;
        m_shown.reset();
        emit arranged();
        m_commands.report(answer.error());
    });
}

void SessionCatalogModel::tellViews()
{
    QList<SessionFacts*> changed;
    for (const auto& [id, facts] : m_facts.asKeyValueRange()) {
        const auto* found = session(id);
        if (facts->take(found ? found->fields : QVariantMap {}))
            changed.append(facts);
    }
    for (auto* facts : std::as_const(changed))
        emit facts->changed();
}

void SessionCatalogModel::reset()
{
    m_sessions.clear();
    m_computers = {};
    m_arrangement.clear();
    m_dosiCanvases.clear();
    m_sending.clear();
    m_views.clear();
    m_attention.clear();
    m_unseen.clear();
    m_complete = false;
    setListed(false);
    m_shown.reset();
    emit arranged();
    tellViews();
    emit forgotten();
    emit sendingChanged();
    emit visibleChanged();
    emit attentionChanged();
    emit dosiCanvasesChanged();
    emit countChanged();
}

void SessionCatalogModel::setListed(bool listed)
{
    if (std::exchange(m_listed, listed) != listed)
        emit listedChanged();
}
}
