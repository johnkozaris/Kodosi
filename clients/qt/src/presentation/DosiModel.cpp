#include "presentation/DosiModel.hpp"
#include "presentation/AgentPictures.hpp"
#include "presentation/CanvasModel.hpp"
#include "presentation/DesktopStateModel.hpp"
#include "presentation/DosiWords.hpp"
#include "presentation/ProjectsModel.hpp"
#include "presentation/SessionActionsModel.hpp"
#include "presentation/SessionCatalogModel.hpp"
#include "presentation/Workspace.hpp"
#include "runtime/RuntimeBridge.hpp"

#include <QJsonArray>
#include <QJsonDocument>
#include <QLocale>
#include <QCoreApplication>
#include <QBuffer>
#include <QClipboard>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QGuiApplication>
#include <QImageReader>
#include <QMimeData>
#include <QPointer>
#include <QThreadPool>
#include <kodosi_runtime.h>

#include <algorithm>
#include <utility>

namespace kodosi {
namespace {
QVariantMap bodyOf(const QVariant& item)
{
    return item.toMap().value(QStringLiteral("body")).toMap();
}

QString kindOf(const QVariant& item)
{
    return bodyOf(item).value(QStringLiteral("kind")).toString();
}

QString turnOf(const QVariant& item)
{
    return item.toMap().value(QStringLiteral("turn")).toString();
}

QString idOf(const QVariant& item)
{
    return item.toMap().value(QStringLiteral("id")).toString();
}

bool grows(const QVariantMap& known, const QVariantMap& next)
{
    auto had = bodyOf(known);
    auto has = bodyOf(next);
    const auto kind = has.value(QStringLiteral("kind")).toString();
    if ((kind != QStringLiteral("text") && kind != QStringLiteral("reasoning")) || !has.value(QStringLiteral("live")).toBool())
        return false;
    const auto before = had.take(QStringLiteral("text")).toString();
    if (before.isEmpty() || !has.take(QStringLiteral("text")).toString().startsWith(before))
        return false;
    auto rest = known;
    auto restNext = next;
    rest.insert(QStringLiteral("body"), had);
    restNext.insert(QStringLiteral("body"), has);
    return rest == restNext;
}

QVariantMap referredEntry(const QVariantList& entries, const QString& reference)
{
    if (reference.isEmpty())
        return {};
    QVariantMap fallback;
    for (const auto& value : entries) {
        const auto entry = value.toMap();
        const auto id = entry.value(QStringLiteral("id")).toString();
        const auto name = entry.value(QStringLiteral("name")).toString();
        if (id == reference || name == reference)
            return entry;
        if (fallback.isEmpty() && ((reference.size() >= 4 && id.endsWith(reference))
                || name.compare(reference, Qt::CaseInsensitive) == 0))
            fallback = entry;
    }
    return fallback;
}

bool openQuestion(const QVariantMap& content)
{
    return content.value(QStringLiteral("kind")).toString() == QStringLiteral("question")
        && content.value(QStringLiteral("answer")).isNull();
}

QJsonValue optional(const QString& value)
{
    return value.isEmpty() ? QJsonValue(QJsonValue::Null) : QJsonValue(value);
}
}

DosiModel::DosiModel(Workspace& workspace, SessionCatalogModel& sessions)
    : m_workspace(workspace)
    , m_sessions(sessions)
    , m_instructions(*this, QStringLiteral("instructions"))
    , m_memory(*this, QStringLiteral("memory"))
{
    connect(&sessions, &SessionCatalogModel::folderGroupsChanged, this, [this] {
        if (!m_items.isEmpty())
            rebuild(false);
    });
    connect(&workspace.m_projects, &ProjectsModel::catalogChanged, this, [this] {
        if (!m_items.isEmpty())
            rebuild(false);
    });
    connect(&workspace.m_desktop, &DesktopStateModel::dosiOpenChanged, this, &DosiModel::refreshSeen);
    connect(&workspace.m_desktop, &DesktopStateModel::sidebarOpenChanged, this, &DosiModel::refreshSeen);
    connect(&sessions, &SessionCatalogModel::dosiCanvasesChanged, this, &DosiModel::canvasChanged);
    connect(&sessions, &SessionCatalogModel::dosiCanvasesChanged, this, [this] {
        if (!m_items.isEmpty())
            rebuild(false);
    });
    connect(&workspace.m_desktop, &DesktopStateModel::dosiCanvasChanged, this, &DosiModel::canvasChanged);
}

QString DosiModel::state() const
{
    const auto value = m_snapshot.value(QStringLiteral("state")).toString();
    return value.isEmpty() ? QStringLiteral("unavailable") : value;
}

bool DosiModel::busy() const
{
    const auto value = state();
    return value == QStringLiteral("working") || value == QStringLiteral("stopping");
}

bool DosiModel::workingHere() const
{
    return m_snapshot.value(QStringLiteral("workingHere")).toBool();
}

QString DosiModel::mood() const
{
    const auto value = state();
    if (value == QStringLiteral("unavailable") || value == QStringLiteral("off"))
        return QStringLiteral("off");
    if (value == QStringLiteral("stopping"))
        return QStringLiteral("stopping");
    if (value != QStringLiteral("working")) {
        if (value == QStringLiteral("idle") && asking())
            return QStringLiteral("asking");
        if (value == QStringLiteral("idle") && !m_items.isEmpty() && kindOf(m_items.last()) == QStringLiteral("notice")
            && bodyOf(m_items.last()).value(QStringLiteral("tone")).toString() != QStringLiteral("stopped"))
            return QStringLiteral("stuck");
        return QStringLiteral("resting");
    }
    if (m_items.isEmpty())
        return QStringLiteral("thinking");
    const auto content = bodyOf(m_items.last());
    const auto last = content.value(QStringLiteral("kind")).toString();
    const auto live = content.value(QStringLiteral("live")).toBool();
    if (last == QStringLiteral("reasoning") && live)
        return QStringLiteral("thinking");
    if (last == QStringLiteral("text") && live)
        return QStringLiteral("talking");
    if (last == QStringLiteral("question"))
        return QStringLiteral("asking");
    if (last == QStringLiteral("tool") && content.value(QStringLiteral("status")).toString() == QStringLiteral("running")) {
        static const QStringList reads { QStringLiteral("look"), QStringLiteral("read"), QStringLiteral("wait"),
            QStringLiteral("search"), QStringLiteral("fetch") };
        return reads.contains(content.value(QStringLiteral("action")).toString()) ? QStringLiteral("reading")
                                                                                   : QStringLiteral("working");
    }
    return QStringLiteral("thinking");
}

QString DosiModel::line() const
{
    const auto value = state();
    if (value == QStringLiteral("unavailable"))
        return tr("Set up Dosi");
    if (value == QStringLiteral("stopping"))
        return tr("Dosi is stopping");
    if (value == QStringLiteral("working")) {
        const auto computer = m_snapshot.value(QStringLiteral("remote")).toObject().value(QStringLiteral("computer")).toString();
        return computer.isEmpty() ? tr("Dosi is working") : tr("Dosi is working on %1").arg(computer);
    }
    if (asking())
        return tr("Dosi has a question");
    return unseen() ? tr("Dosi answered") : tr("Ask Dosi");
}

bool DosiModel::unseen() const
{
    return !busy() && !m_items.isEmpty() && turnOf(m_items.last()) != m_seenTurn
        && kindOf(m_items.last()) != QStringLiteral("person");
}

bool DosiModel::asking() const
{
    return std::any_of(m_items.cbegin(), m_items.cend(), [](const QVariant& item) { return openQuestion(bodyOf(item)); });
}

QVariantList DosiModel::touched() const
{
    QVariantList result;
    if (!busy() || m_items.isEmpty())
        return result;
    const auto turn = turnOf(m_items.last());
    QStringList keys;
    for (auto item = m_items.crbegin(); item != m_items.crend() && result.size() < 3; ++item) {
        if (turnOf(*item) != turn || kindOf(*item) != QStringLiteral("tool"))
            continue;
        const auto target = bodyOf(*item).value(QStringLiteral("target")).toMap();
        const auto kind = target.value(QStringLiteral("kind")).toString();
        const auto value = target.value(QStringLiteral("value")).toString();
        const auto key = kind + QLatin1Char(':') + value;
        if ((kind != QStringLiteral("terminal") && kind != QStringLiteral("project")) || keys.contains(key))
            continue;
        const auto id = kind == QStringLiteral("terminal") ? terminalId(value) : projectId(value);
        if (id.isEmpty())
            continue;
        keys.append(key);
        result.prepend(QVariantMap { { QStringLiteral("kind"), kind }, { QStringLiteral("id"), id }, { QStringLiteral("key"), key } });
    }
    return result;
}

QString DosiModel::liveTurn() const
{
    return busy() && !m_items.isEmpty() ? turnOf(m_items.last()) : QString {};
}

bool DosiModel::pending() const
{
    if (state() != QStringLiteral("working") || !m_snapshot.value(QStringLiteral("remote")).toObject().isEmpty())
        return false;
    if (m_items.isEmpty())
        return true;
    const auto turn = turnOf(m_items.last());
    for (auto item = m_items.crbegin(); item != m_items.crend() && turnOf(*item) == turn; ++item) {
        const auto content = bodyOf(*item);
        if (content.value(QStringLiteral("live")).toBool() || openQuestion(content)
            || content.value(QStringLiteral("status")).toString() == QStringLiteral("running"))
            return false;
    }
    return true;
}

QVariantMap DosiModel::details() const
{
    QStringList agents;
    for (const auto& value : m_snapshot.value(QStringLiteral("agents")).toArray()) {
        const auto agent = value.toObject();
        if (agent.value(QStringLiteral("installed")).toBool())
            agents.append(agent.value(QStringLiteral("agent")).toString());
    }
    const auto shared = m_snapshot.value(QStringLiteral("shared")).toBool();
    const auto started = m_snapshot.value(QStringLiteral("conversation")).toObject().value(QStringLiteral("startedAt"));
    const auto place = shared ? tr("on all your computers") : tr("on this computer");
    const auto conversation = started.isDouble()
        ? tr("Started %1, %2").arg(QLocale().toString(QDateTime::fromMSecsSinceEpoch(started.toInteger()), QLocale::ShortFormat), place)
        : place;
    return {
        { QStringLiteral("remote"), m_snapshot.value(QStringLiteral("remote")).toObject().value(QStringLiteral("computer")).toString() },
        { QStringLiteral("earlier"), m_earlier },
        { QStringLiteral("loadingEarlier"), m_loadingEarlier },
        { QStringLiteral("queued"), m_snapshot.value(QStringLiteral("queued")).toArray().toVariantList() },
        { QStringLiteral("shared"), shared },
        { QStringLiteral("syncProblem"), m_snapshot.value(QStringLiteral("syncProblem")).toString() },
        { QStringLiteral("folder"), m_snapshot.value(QStringLiteral("folder")).toString() },
        { QStringLiteral("conversation"), conversation },
        { QStringLiteral("setup"), m_snapshot.value(QStringLiteral("setup")).toObject().toVariantMap() },
        { QStringLiteral("agents"), agents },
    };
}

void DosiModel::setDraft(const QString& draft)
{
    if (m_draft == draft)
        return;
    m_draft = draft;
    emit draftChanged();
}

QStringList DosiModel::attachmentNames() const
{
    QStringList names;
    for (const auto& file : m_files)
        names.append(file.ink.isEmpty() ? QFileInfo(file.path).fileName() : QStringLiteral("ink.png"));
    return names;
}

qint64 DosiModel::attachmentBytes() const
{
    qint64 bytes = 0;
    for (const auto& file : m_files)
        bytes += file.ink.isEmpty() ? QFileInfo(file.path).size() : file.ink.size();
    return bytes;
}

bool DosiModel::addInk(const QString& encoded)
{
    if (filesHeld() || m_files.size() >= KODOSI_MESSAGE_MAX_FILES)
        return false;
    const auto png = inkPicture(encoded);
    if (png.isEmpty() || attachmentBytes() + png.size() > KODOSI_MESSAGE_MAX_BYTES)
        return false;
    m_files.append({ .path = {}, .ink = png });
    emit draftChanged();
    return true;
}

void DosiModel::addFiles(const QList<QUrl>& files, quint64 version)
{
    if (version != m_draftVersion || filesHeld() || files.isEmpty())
        return;
    auto kept = m_files;
    auto bytes = attachmentBytes();
    for (const auto& url : files) {
        const QFileInfo file(url.toLocalFile());
        if (!url.isLocalFile() || !file.isFile() || !file.isReadable()) {
            m_workspace.setError(unreadableFile());
            return;
        }
        const auto path = QDir::toNativeSeparators(file.absoluteFilePath());
        if (std::ranges::any_of(kept, [&path](const DraftFile& entry) { return entry.path == path; }))
            continue;
        if (kept.size() >= KODOSI_MESSAGE_MAX_FILES || file.size() > KODOSI_MESSAGE_MAX_BYTES - bytes) {
            m_workspace.setError(QCoreApplication::translate("kodosi::SessionChat", "A message takes up to %1 files, %2 MB in all.")
                    .arg(KODOSI_MESSAGE_MAX_FILES).arg(KODOSI_MESSAGE_MAX_BYTES >> 20));
            return;
        }
        kept.append({ .path = path, .ink = {} });
        bytes += file.size();
    }
    m_files = kept;
    emit draftChanged();
}

void DosiModel::removeFile(int index)
{
    if (!filesHeld() && index >= 0 && index < m_files.size()) {
        m_files.removeAt(index);
        emit draftChanged();
    }
}

bool DosiModel::pasteFiles()
{
    const auto version = m_draftVersion;
    const auto* mime = QGuiApplication::clipboard()->mimeData();
    if (!mime || !mime->hasUrls())
        return false;
    const auto urls = mime->urls();
    if (urls.isEmpty() || !std::ranges::all_of(urls, &QUrl::isLocalFile))
        return false;
    addFiles(urls, version);
    return true;
}

DosiModel::Submission::~Submission()
{
    if (!pictures.isEmpty())
        removePictureFiles(std::move(pictures));
}

void DosiModel::finishSend(bool accepted)
{
    // A previous chat's receipt can only offer unsent words for review.
    const auto sent = std::exchange(m_sending, {});
    const bool current = sent->version == m_draftVersion;
    if (accepted && current)
        m_files.clear();
    else if (!accepted && current && m_draft.isEmpty())
        m_draft = sent->words;
    else if (!accepted)
        m_returned = sent->words;
    emit draftChanged();
}

void DosiModel::resolveDraft(bool restore)
{
    if (m_returned.isEmpty())
        return;
    const auto words = std::exchange(m_returned, {});
    if (restore)
        m_draft = m_draft.isEmpty() ? words : words + QLatin1Char('\n') + m_draft;
    emit draftChanged();
}

QVariantMap DosiModel::canvas() const
{
    const auto canvases = m_sessions.dosiCanvases();
    const auto picked = m_workspace.m_desktop.dosiCanvasComputer();
    const auto wanted = picked.isEmpty()
        ? m_snapshot.value(QStringLiteral("last")).toObject().value(QStringLiteral("device")).toString() : picked;
    for (const auto& canvas : canvases) {
        if (const auto fields = canvas.toMap(); fields.value(QStringLiteral("computerId")).toString() == wanted)
            return fields;
    }
    return canvases.isEmpty() ? QVariantMap {} : canvases.first().toMap();
}

void DosiModel::ask(const QString& words)
{
    const auto written = m_draft.trimmed();
    setDraft(written.isEmpty() ? words : written + QLatin1Char('\n') + words);
    m_workspace.m_desktop.openDosi();
    emit asked();
}

QJsonObject DosiModel::context() const
{
    const auto& desktop = m_workspace.m_desktop;
    QString terminal;
    QString project;
    if (desktop.activeView() == DesktopStateModel::Sessions) {
        terminal = desktop.selectedSessionId();
    } else if (desktop.activeView() == DesktopStateModel::Projects) {
        project = m_workspace.m_projects.selectedProjectId();
        if (!project.isEmpty())
            terminal = m_workspace.m_projects.presentation().value(QStringLiteral("terminal")).toString();
    }
    if (terminal.isEmpty() && project.isEmpty())
        return {};
    return { { QStringLiteral("terminal"), optional(terminal) }, { QStringLiteral("project"), optional(project) } };
}

void DosiModel::send(const QString& text)
{
    const bool draft = text.isEmpty();
    const auto message = (draft ? m_draft : text).trimmed();
    if (state() == QStringLiteral("unavailable") || (message.isEmpty() && (!draft || m_files.isEmpty())))
        return;
    const auto type = QStringLiteral("dosi.send");
    QJsonObject values { { QStringLiteral("text"), message } };
    if (const auto where = context(); !where.isEmpty())
        values.insert(QStringLiteral("context"), where);
    if (!draft) {
        request(type, values);
        return;
    }
    // Keep at most one unanswered message, including while its chat is being replaced.
    if (m_sending || !m_returned.isEmpty())
        return;
    const auto attached = m_files;
    const auto sent = std::make_shared<Submission>();
    sent->version = ++m_draftVersion;
    sent->words = std::exchange(m_draft, {});
    m_sending = sent;
    const QPointer<DosiModel> owner(this);
    auto submit = [owner, sent, type, values = std::move(values)](QStringList files, bool ready) mutable {
        if (!owner || owner->m_sending != sent)
            return;
        if (owner->m_draftVersion != sent->version) {
            owner->finishSend(false);
            return;
        }
        if (ready) {
            if (!sent->pictures.isEmpty())
                values.insert(QStringLiteral("pictures"), QJsonArray::fromStringList(sent->pictures));
            if (!files.isEmpty())
                values.insert(QStringLiteral("files"), QJsonArray::fromStringList(files));
            if (!owner->request(type, std::move(values), QString {}).isEmpty())
                return;
        } else {
            owner->m_workspace.setError(unreadablePicture());
        }
        if (owner && owner->m_sending == sent)
            owner->finishSend(false);
    };
    emit draftChanged();
    if (!owner || owner->m_sending != sent)
        return;
    if (attached.isEmpty() || owner->m_draftVersion != sent->version) {
        submit({}, true);
        return;
    }
    QThreadPool::globalInstance()->start([attached, sent, submit = std::move(submit)]() mutable {
        QStringList files;
        const auto ready = std::ranges::all_of(attached, [&](const DraftFile& item) {
            if (item.ink.isEmpty() && QImageReader::imageFormat(item.path).isEmpty()) {
                files.append(item.path);
                return true;
            }
            QFile file(item.path);
            QBuffer ink;
            ink.setData(item.ink);
            QIODevice& source = item.ink.isEmpty() ? static_cast<QIODevice&>(file) : ink;
            sent->pictures.append(agentPictureFile());
            return source.open(QIODevice::ReadOnly) && readyPicture(source, sent->pictures.last()).has_value();
        });
        QMetaObject::invokeMethod(QCoreApplication::instance(), [submit = std::move(submit), files, ready]() mutable {
            submit(files, ready);
        });
    });
}

void DosiModel::stop()
{
    request(QStringLiteral("dosi.stop"));
}

void DosiModel::unqueue(const QString& id)
{
    request(QStringLiteral("dosi.unqueue"), { { QStringLiteral("queuedId"), id } });
}

void DosiModel::use(bool on)
{
    m_workspace.m_desktop.setDosiOn(on);
    request(QStringLiteral("dosi.use"), { { QStringLiteral("on"), on } });
}

void DosiModel::answer(const QString& itemId, const QStringList& choices)
{
    request(QStringLiteral("dosi.answer"),
        { { QStringLiteral("itemId"), itemId }, { QStringLiteral("choices"), QJsonArray::fromStringList(choices) } });
}

void DosiModel::renew()
{
    request(QStringLiteral("dosi.new"));
}

void DosiModel::choose(const QVariantMap& change)
{
    QJsonObject value { { QStringLiteral("type"), change.value(QStringLiteral("type")).toString() } };
    const QStringList keys = value.value(QStringLiteral("type")).toString() == QStringLiteral("pick")
        ? QStringList { QStringLiteral("agent"), QStringLiteral("account"), QStringLiteral("model"), QStringLiteral("effort") }
        : QStringList { QStringLiteral("agent") };
    for (const auto& key : keys)
        value.insert(key, optional(change.value(key).toString()));
    request(QStringLiteral("dosi.setup"), { { QStringLiteral("change"), value } }, QString {});
}

DosiFile::DosiFile(DosiModel& owner, QString name)
    : m_owner(owner)
    , m_name(std::move(name))
{
}

void DosiFile::setText(const QString& text)
{
    if (!loaded() || m_text == text)
        return;
    m_text = text;
    emit changed();
}

void DosiFile::load()
{
    if (m_request.isEmpty() && (!m_stored || m_text == *m_stored))
        submit(QJsonValue::Undefined);
}

void DosiFile::save()
{
    if (dirty())
        submit(m_text);
}

void DosiFile::restore()
{
    if (m_edited)
        submit(QJsonValue::Null);
}

void DosiFile::submit(QJsonValue text)
{
    if (m_saving)
        return;
    const bool writing = !text.isUndefined();
    const auto type = QStringLiteral("dosi.") + m_name + (writing ? QStringLiteral(".write") : QStringLiteral(".read"));
    QJsonObject values;
    if (writing)
        values.insert(QStringLiteral("text"), text);
    const auto id = m_owner.request(type, std::move(values), m_text, this);
    if (id.isEmpty())
        return;
    m_request = id;
    m_saving = writing;
    m_message.clear();
    emit changed();
}

void DosiFile::finish(const QJsonObject& event, const QString& submitted)
{
    if (m_request != event.value(QStringLiteral("requestId")).toString())
        return;
    m_request.clear();
    m_saving = false;
    m_message = event.value(QStringLiteral("message")).toString();
    if (const auto file = event.value(m_name); file.isObject()) {
        const auto stored = file.toObject();
        m_stored = stored.value(QStringLiteral("text")).toString();
        m_edited = stored.value(QStringLiteral("edited")).toBool();
        if (m_text == submitted)
            m_text = *m_stored;
    }
    emit changed();
}

void DosiFile::clear()
{
    m_stored.reset();
    m_problem.clear();
    m_text.clear();
    m_request.clear();
    m_message.clear();
    m_saving = false;
    m_edited = false;
    emit changed();
}

QVariantMap DosiModel::memoryUsage(const QString& text)
{
    const auto bytes = text.toUtf8();
    const auto usage = kodosi_dosi_memory_usage(
        reinterpret_cast<const uint8_t*>(bytes.constData()), static_cast<uintptr_t>(bytes.size()));
    return { { QStringLiteral("lines"), static_cast<int>(usage.lines) },
        { QStringLiteral("maxLines"), static_cast<int>(usage.max_lines) },
        { QStringLiteral("bytes"), bytes.size() },
        { QStringLiteral("maxBytes"), static_cast<int>(usage.max_bytes) },
        { QStringLiteral("valid"), usage.valid } };
}

void DosiModel::loadEarlier()
{
    if (!m_earlier || m_loadingEarlier || m_items.isEmpty())
        return;
    m_loadingEarlier = true;
    emit changed();
    const auto first = idOf(m_items.first());
    request(QStringLiteral("dosi.history"), { { QStringLiteral("before"), first } }, first);
}

void DosiModel::open(const QString& place, const QString& value)
{
    auto& desktop = m_workspace.m_desktop;
    if (place == QStringLiteral("terminal")) {
        if (const auto id = terminalId(value); !id.isEmpty())
            m_workspace.m_sessionActions.activate(id);
    } else if (place == QStringLiteral("project")) {
        if (const auto id = projectId(value); !id.isEmpty()) {
            desktop.setActiveView(DesktopStateModel::Projects);
            m_workspace.m_projects.open(id);
        }
    } else if (place == QStringLiteral("terminals")) {
        desktop.setActiveView(DesktopStateModel::Sessions);
    }
}

QVariantMap DosiModel::confirmedCanvas(const QVariantMap& item) const
{
    const auto body = bodyOf(item);
    const auto target = body.value(QStringLiteral("target")).toMap().value(QStringLiteral("canvas")).toMap();
    const auto key = target.value(QStringLiteral("key")).toString();
    const auto device = target.value(QStringLiteral("device")).toString();
    if (key.isEmpty() || body.value(QStringLiteral("action")) != QStringLiteral("show")
        || (device.isEmpty() && !item.value(QStringLiteral("computer")).toString().isEmpty()))
        return {};
    const auto* session = m_sessions.dosiCanvas(device);
    if (!session)
        return {};
    QVariantMap result { { QStringLiteral("canvasId"), session->id }, { QStringLiteral("computerId"), session->hostDeviceId },
        { QStringLiteral("key"), key } };
    if (key == QStringLiteral("browser") || key == QStringLiteral("screen"))
        return session->canvas.contains(key) ? result : QVariantMap {};
    if (body.value(QStringLiteral("status")) == QStringLiteral("done")) {
        for (const auto& entry : session->canvas.value(QStringLiteral("items")).toList()) {
            const auto file = entry.toMap();
            if (file.value(QStringLiteral("key")) == key && !file.value(QStringLiteral("missing")).toBool()) {
                result.insert(QStringLiteral("name"), file.value(QStringLiteral("name")));
                return result;
            }
        }
    }
    return {};
}

void DosiModel::show(const QString& itemId, const QString& sessionId, const QString& key)
{
    const auto found = std::ranges::find(m_items, itemId, idOf);
    if (found == m_items.end() || sessionId.isEmpty() || key.isEmpty() || !m_workspace.m_canvas)
        return;
    const auto chosen = confirmedCanvas(found->toMap());
    if (chosen.value(QStringLiteral("canvasId")).toString() != sessionId || chosen.value(QStringLiteral("key")).toString() != key)
        return;
    auto& desktop = m_workspace.m_desktop;
    desktop.setDosiCanvasComputer(chosen.value(QStringLiteral("computerId")).toString());
    m_workspace.m_canvas->reveal(sessionId, key);
    desktop.openDosi();
    desktop.setDosiCanvasShown(true);
}

QString DosiModel::terminalId(const QString& reference) const
{
    return idOf(referredEntry(m_sessions.sessions(), reference));
}

QString DosiModel::projectId(const QString& reference) const
{
    return idOf(referredEntry(m_workspace.m_projects.projects(), reference));
}

QString DosiModel::moodLabel(const QString& name)
{
    return DosiWords::mood(name);
}

void DosiModel::apply(const QString& type, const QJsonObject& event)
{
    if (type == QStringLiteral("dosi.snapshot"))
        applySnapshot(event.value(QStringLiteral("dosi")).toObject());
    else if (type == QStringLiteral("dosi.item"))
        upsert(event.value(QStringLiteral("item")).toObject().toVariantMap());
    else if (type == QStringLiteral("dosi.result") || type == QStringLiteral("dosi.error"))
        receive(event, type == QStringLiteral("dosi.result"));
}

void DosiModel::applySnapshot(const QJsonObject& dosi)
{
    const auto conversation = [](const QJsonObject& snapshot) {
        return snapshot.value(QStringLiteral("conversation")).toObject().value(QStringLiteral("id")).toString();
    };
    const auto previous = conversation(m_snapshot);
    const bool replaced = m_snapshot.isEmpty() || previous != conversation(dosi);
    const bool moved = m_snapshot.value(QStringLiteral("last")) != dosi.value(QStringLiteral("last"));
    const bool retireDraft = replaced && !previous.isEmpty();
    if (retireDraft) {
        // The first conversation can arrive before the first receipt. Only a replacement retires its picks.
        ++m_draftVersion;
        m_files.clear();
    }
    m_snapshot = dosi;
    for (auto* file : { &m_memory, &m_instructions }) {
        const auto problem = dosi.value(file->name() + QStringLiteral("Problem")).toString();
        if (std::exchange(file->m_problem, problem) != problem)
            emit file->changed();
    }
    if (moved)
        emit canvasChanged();
    m_workspace.m_desktop.setDosiOn(state() != QStringLiteral("off"));
    const auto items = dosi.value(QStringLiteral("items")).toArray().toVariantList();
    qsizetype start = -1;
    if (!replaced && dosi.value(QStringLiteral("earlier")).toBool() && !items.isEmpty()) {
        const auto first = idOf(items.first());
        for (qsizetype index = 0; index < m_items.size(); ++index) {
            if (idOf(m_items.at(index)) == first) {
                start = index;
                break;
            }
        }
    }
    if (start < 0) {
        m_items = items;
        m_earlier = dosi.value(QStringLiteral("earlier")).toBool();
    } else {
        m_items = m_items.mid(0, start) + items;
    }
    if (!m_primed && !conversation(dosi).isEmpty()) {
        m_primed = true;
        if (!busy() && !m_items.isEmpty())
            m_seenTurn = turnOf(m_items.last());
    }
    rebuild();
    if (retireDraft)
        emit draftChanged();
}

void DosiModel::upsert(const QVariantMap& item)
{
    const auto id = idOf(item);
    const auto found = std::find_if(m_items.rbegin(), m_items.rend(), [&](const QVariant& entry) { return idOf(entry) == id; });
    if (found == m_items.rend()) {
        m_items.append(item);
    } else {
        const bool grew = grows(found->toMap(), item);
        *found = item;
        if (grew && grow(item))
            return;
    }
    touch(item);
    rebuild();
}

bool DosiModel::grow(const QVariantMap& item)
{
    const auto id = idOf(item);
    const auto found = std::find_if(m_rows.rbegin(), m_rows.rend(), [&](const QVariant& row) { return idOf(row) == id; });
    if (found == m_rows.rend())
        return false;
    auto row = found->toMap();
    const auto kind = row.value(QStringLiteral("kind")).toString();
    if (kind != kindOf(item))
        return false;
    const auto words = bodyOf(item).value(QStringLiteral("text")).toString();
    row.insert(QStringLiteral("text"), words);
    *found = row;
    m_thread.setValue(m_rows.rend() - found - 1, row);
    if (const auto shown = m_prose.find(id); shown != m_prose.end())
        shown->rows->setValuesFrom(shown->reading.read(words), shown->reading.blocks());
    return true;
}

void DosiModel::showRows()
{
    QSet<QString> kept;
    for (const auto& value : std::as_const(m_rows)) {
        const auto row = value.toMap();
        if (row.value(QStringLiteral("kind")).toString() != QStringLiteral("text"))
            continue;
        const auto id = idOf(row);
        kept.insert(id);
        auto& shown = m_prose[id];
        if (!shown.rows) {
            shown.rows = new KeyedListModel(this);
            shown.rows->setKey(QStringLiteral("key"));
        }
        shown.rows->setValuesFrom(shown.reading.read(row.value(QStringLiteral("text")).toString()), shown.reading.blocks());
    }
    m_prose.removeIf([&kept](const auto& entry) {
        if (kept.contains(entry.key()))
            return false;
        entry.value().rows->deleteLater();
        return true;
    });
    m_thread.setValues(m_rows);
}

KeyedListModel* DosiModel::prose(const QString& id) const
{
    const auto shown = m_prose.constFind(id);
    return shown == m_prose.cend() ? nullptr : shown->rows;
}

void DosiModel::touch(const QVariantMap& item)
{
    const auto content = bodyOf(item);
    const auto target = content.value(QStringLiteral("target")).toMap();
    if (content.value(QStringLiteral("kind")).toString() != QStringLiteral("tool")
        || target.value(QStringLiteral("kind")).toString() != QStringLiteral("terminal"))
        return;
    const auto session = terminalId(target.value(QStringLiteral("value")).toString());
    if (session.isEmpty())
        return;
    const auto id = idOf(item);
    auto current = m_touches.value(session).toMap();
    if (!m_touched.contains(id)) {
        if (m_touched.size() >= 512)
            m_touched.clear();
        m_touched.insert(id);
        current = { { QStringLiteral("count"), current.value(QStringLiteral("count")).toInt() + 1 }, { QStringLiteral("item"), id } };
    } else if (current.value(QStringLiteral("item")).toString() != id) {
        return;
    }
    static const QStringList shown { QStringLiteral("type"), QStringLiteral("press"), QStringLiteral("interrupt") };
    current.insert(QStringLiteral("said"), DosiWords::said(content));
    current.insert(QStringLiteral("running"), content.value(QStringLiteral("status")).toString() == QStringLiteral("running"));
    current.insert(QStringLiteral("shows"), shown.contains(content.value(QStringLiteral("action")).toString()));
    m_touches.insert(session, current);
    emit touchesChanged();
}

void DosiModel::receive(const QJsonObject& event, bool accepted)
{
    const auto pending = m_pending.take(event.value(QStringLiteral("requestId")).toString());
    if (pending.file) {
        pending.file->finish(event, pending.value);
        return;
    }
    if (pending.operation == QStringLiteral("dosi.send") && m_sending)
        finishSend(accepted);
    const auto history = pending.operation == QStringLiteral("dosi.history");
    if (history)
        m_loadingEarlier = false;
    if (!accepted) {
        if (history)
            emit changed();
        if (!event.value(QStringLiteral("refused")).toBool())
            m_workspace.setError(event.value(QStringLiteral("message")).toString());
        return;
    }
    if (pending.operation == QStringLiteral("dosi.setup"))
        emit saved();
    if (!history)
        return;
    const auto page = event.value(QStringLiteral("page")).toObject();
    if (!m_items.isEmpty() && idOf(m_items.first()) == pending.value) {
        QSet<QString> known;
        for (const auto& item : std::as_const(m_items))
            known.insert(idOf(item));
        QVariantList earlier;
        for (const auto& value : page.value(QStringLiteral("items")).toArray()) {
            const auto item = value.toObject().toVariantMap();
            if (!known.contains(idOf(item)))
                earlier.append(item);
        }
        m_items = earlier + m_items;
        m_earlier = page.value(QStringLiteral("earlier")).toBool();
    }
    rebuild();
}

QString DosiModel::request(const QString& type, QJsonObject values, std::optional<QString> tracked, DosiFile* file)
{
    const auto id = m_workspace.sendRequest(type, std::move(values));
    if (!id.isEmpty() && tracked)
        m_pending.insert(id, { type, *tracked, file });
    return id;
}

QVariantMap DosiModel::present(const QVariantMap& item) const
{
    const auto tool = bodyOf(item);
    const auto target = tool.value(QStringLiteral("target")).toMap();
    const auto targetKind = target.value(QStringLiteral("kind")).toString();
    const auto targetValue = target.value(QStringLiteral("value")).toString();
    const auto action = tool.value(QStringLiteral("action")).toString();
    const auto progress = tool.value(QStringLiteral("status")).toString();
    static const QStringList openable { QStringLiteral("terminal"), QStringLiteral("project"),
        QStringLiteral("terminals"), QStringLiteral("url") };
    const bool shows = target.contains(QStringLiteral("canvas"));
    const auto destination = shows ? confirmedCanvas(item) : QVariantMap {};
    const auto id = idOf(item);
    QVariantMap shown { { QStringLiteral("itemKind"), QStringLiteral("tool") }, { QStringLiteral("id"), id },
        { QStringLiteral("item"), id }, { QStringLiteral("action"), action },
        { QStringLiteral("status"), progress }, { QStringLiteral("running"), progress == QStringLiteral("running") },
        { QStringLiteral("text"), tool.value(QStringLiteral("text")).toString() },
        { QStringLiteral("output"), tool.value(QStringLiteral("output")).toString() },
        { QStringLiteral("hasOutput"), !tool.value(QStringLiteral("output")).isNull() },
        { QStringLiteral("targetKind"), targetKind }, { QStringLiteral("targetValue"), targetValue },
        { QStringLiteral("receipt"), DosiWords::receipt(tool) }, { QStringLiteral("icon"), DosiWords::deed(action).icon },
        { QStringLiteral("openable"), shows ? !destination.isEmpty() : openable.contains(targetKind) }, { QStringLiteral("onCanvas"), shows } };
    shown.insert(destination);
    const bool terminal = targetKind == QStringLiteral("terminal");
    if (terminal || targetKind == QStringLiteral("project")) {
        const auto entry = referredEntry(terminal ? m_sessions.sessions() : m_workspace.m_projects.projects(), targetValue);
        shown.insert(terminal ? QStringLiteral("sessionId") : QStringLiteral("projectId"), idOf(entry));
        shown.insert(QStringLiteral("targetName"), entry.value(QStringLiteral("name")).toString());
    }
    return shown;
}

QVariantMap DosiModel::row(const QVariantMap& item, bool starts, const QVariantMap& file) const
{
    const auto id = idOf(item);
    const auto content = bodyOf(item);
    const auto type = content.value(QStringLiteral("kind")).toString();
    QVariantMap shown { { QStringLiteral("id"), id }, { QStringLiteral("turn"), turnOf(item) },
        { QStringLiteral("starts"), starts }, { QStringLiteral("kind"), type },
        { QStringLiteral("computer"), item.value(QStringLiteral("computer")).toString() } };
    if (!file.isEmpty()) {
        shown.insert(file);
        shown.insert(QStringLiteral("kind"), QStringLiteral("canvasFile"));
        const auto output = content.value(QStringLiteral("output")).toString();
        if (!output.isEmpty())
            shown.insert(QStringLiteral("outputs"), QStringList { output });
        return shown;
    }
    if (type == QStringLiteral("question")) {
        const auto reference = content.value(QStringLiteral("terminal")).toString();
        shown.insert(QStringLiteral("question"), content.value(QStringLiteral("question")).toString());
        shown.insert(QStringLiteral("options"), content.value(QStringLiteral("options")).toStringList());
        shown.insert(QStringLiteral("multiple"), content.value(QStringLiteral("multiple")).toBool());
        shown.insert(QStringLiteral("sessionId"), terminalId(reference));
        return shown;
    }
    shown.insert(QStringLiteral("text"), content.value(QStringLiteral("text")).toString());
    shown.insert(QStringLiteral("live"), content.value(QStringLiteral("live")).toBool());
    if (type == QStringLiteral("person")) {
        QStringList files;
        for (const auto& file : content.value(QStringLiteral("attachments")).toList())
            files.append(file.toMap().value(QStringLiteral("name")).toString());
        shown.insert(QStringLiteral("files"), files);
        for (const auto& ask : m_snapshot.value(QStringLiteral("asks")).toArray()) {
            const auto waiting = ask.toObject();
            if (waiting.value(QStringLiteral("item")).toString() == id) {
                shown.insert(QStringLiteral("waiting"),
                    waiting.value(QStringLiteral("computer")).toObject().value(QStringLiteral("name")).toString());
                shown.insert(QStringLiteral("cancellation"), waiting.value(QStringLiteral("cancellation")).toString());
            }
        }
    }
    if (type == QStringLiteral("reasoning"))
        shown.insert(QStringLiteral("seconds"),
            content.value(QStringLiteral("seconds")).isNull() ? -1 : content.value(QStringLiteral("seconds")).toInt());
    if (type == QStringLiteral("notice"))
        shown.insert(QStringLiteral("tone"), content.value(QStringLiteral("tone")).toString());
    return shown;
}

QVariantMap DosiModel::workRow(const QJsonArray& indices, const QJsonObject& work, bool starts) const
{
    const auto first = m_items.at(indices.first().toInteger()).toMap();
    // Work offsets also count thoughts, text and questions. Only tool slots need a presentation here.
    QList<QVariantMap> tools(indices.size());
    QVariantList steps;
    QVariantList bodies;
    QStringList thoughts;
    QVariantList decisions;
    for (qsizetype i = 0; i < indices.size(); ++i) {
        const auto item = m_items.at(indices.at(i).toInteger()).toMap();
        const auto content = bodyOf(item);
        const auto kind = content.value(QStringLiteral("kind")).toString();
        if (kind == QStringLiteral("reasoning")) {
            thoughts.append(content.value(QStringLiteral("text")).toString());
        } else if (kind == QStringLiteral("tool")) {
            tools[i] = present(item);
            bodies.append(content);
            steps.append(tools.at(i));
        } else if (kind == QStringLiteral("text")) {
            steps.append(QVariantMap { { QStringLiteral("itemKind"), kind }, { QStringLiteral("id"), idOf(item) },
                { QStringLiteral("text"), content.value(QStringLiteral("text")) } });
        } else if (kind == QStringLiteral("question")) {
            const auto chosen = content.value(QStringLiteral("answer")).toStringList();
            QVariantMap decision { { QStringLiteral("itemKind"), kind }, { QStringLiteral("id"), idOf(item) },
                { QStringLiteral("question"), content.value(QStringLiteral("question")) },
                { QStringLiteral("answered"), chosen.isEmpty() ? tr("not answered") : chosen.join(QStringLiteral(", ")) },
                { QStringLiteral("skipped"), chosen.isEmpty() } };
            decisions.append(decision);
            steps.append(decision);
        }
    }

    QVariantList marks;
    for (const auto& offset : work.value(QStringLiteral("marks")).toArray())
        marks.append(tools.at(offset.toInteger()));
    QVariantList touched;
    for (const auto& offset : work.value(QStringLiteral("touched")).toArray()) {
        const auto& tool = tools.at(offset.toInteger());
        const auto value = tool.value(QStringLiteral("targetValue")).toString();
        const auto name = tool.value(QStringLiteral("targetName")).toString();
        touched.append(QVariantMap { { QStringLiteral("kind"), tool.value(QStringLiteral("targetKind")) },
            { QStringLiteral("value"), value }, { QStringLiteral("label"), name.isEmpty() ? value : name },
            { QStringLiteral("sessionId"), tool.value(QStringLiteral("sessionId")).toString() },
            { QStringLiteral("projectId"), tool.value(QStringLiteral("projectId")).toString() }, { QStringLiteral("tool"), tool } });
        if (touched.size() == 3)
            break;
    }
    QVariantList changedFiles;
    for (const auto& offset : work.value(QStringLiteral("edits")).toArray()) {
        const auto& tool = tools.at(offset.toInteger());
        changedFiles.append(QVariantMap { { QStringLiteral("id"), idOf(tool) },
            { QStringLiteral("path"), tool.value(QStringLiteral("targetValue")) },
            { QStringLiteral("action"), tool.value(QStringLiteral("action")) } });
    }
    const auto seconds = work.value(QStringLiteral("seconds")).toInteger();
    return {
        { QStringLiteral("id"), QStringLiteral("work.") + idOf(first) },
        { QStringLiteral("turn"), turnOf(first) },
        { QStringLiteral("starts"), starts },
        { QStringLiteral("kind"), QStringLiteral("work") },
        { QStringLiteral("computer"), first.value(QStringLiteral("computer")).toString() },
        { QStringLiteral("steps"), steps },
        { QStringLiteral("marks"), marks },
        { QStringLiteral("touched"), touched },
        { QStringLiteral("thoughts"), thoughts },
        { QStringLiteral("decisions"), decisions },
        { QStringLiteral("changedFiles"), changedFiles },
        { QStringLiteral("stepCount"), static_cast<int>(bodies.size()) },
        { QStringLiteral("decisionCount"), static_cast<int>(decisions.size()) },
        { QStringLiteral("failedCount"), work.value(QStringLiteral("failed")).toInt() },
        { QStringLiteral("running"), work.value(QStringLiteral("running")).toBool() },
        { QStringLiteral("summary"), bodies.isEmpty() ? QString {} : DosiWords::summary(bodies) },
        { QStringLiteral("duration"), seconds > 0 ? QString::number(seconds) + QLatin1Char('s') : QString {} },
    };
}

QVariantList DosiModel::buildRows(const QDateTime& now) const
{
    QVariantList result;
    QJsonArray entries;
    QHash<qsizetype, QVariantMap> files;
    for (const auto& value : m_items) {
        const auto item = value.toMap();
        const auto body = bodyOf(item);
        const auto kind = body.value(QStringLiteral("kind")).toString();
        QJsonObject entry {
            { QStringLiteral("turn"), turnOf(item) },
            { QStringLiteral("at"), item.value(QStringLiteral("at")).toLongLong() },
            { QStringLiteral("computer"), optional(item.value(QStringLiteral("computer")).toString()) },
            { QStringLiteral("kind"), kind },
        };
        if (kind == QStringLiteral("text") || kind == QStringLiteral("reasoning")) {
            entry.insert(QStringLiteral("empty"), body.value(QStringLiteral("text")).toString().isEmpty());
            entry.insert(QStringLiteral("live"), body.value(QStringLiteral("live")).toBool());
            if (const auto seconds = body.value(QStringLiteral("seconds")); !seconds.isNull())
                entry.insert(QStringLiteral("seconds"), seconds.toLongLong());
        } else if (kind == QStringLiteral("question")) {
            entry.insert(QStringLiteral("answered"), !body.value(QStringLiteral("answer")).isNull());
        } else if (kind == QStringLiteral("tool")) {
            entry.insert(QStringLiteral("status"), optional(body.value(QStringLiteral("status")).toString()));
            entry.insert(QStringLiteral("action"), optional(body.value(QStringLiteral("action")).toString()));
            const auto target = body.value(QStringLiteral("target")).toMap();
            const auto targetKind = target.value(QStringLiteral("kind")).toString();
            if (!targetKind.isEmpty())
                entry.insert(QStringLiteral("target"), QJsonArray { targetKind, target.value(QStringLiteral("value")).toString() });
            if (const auto file = confirmedCanvas(item); file.contains(QStringLiteral("name"))) {
                files.insert(entries.size(), file);
                entry.insert(QStringLiteral("file"), QJsonArray { file.value(QStringLiteral("canvasId")).toString(),
                    file.value(QStringLiteral("key")).toString() });
            }
        }
        entries.append(entry);
    }
    const auto input = QJsonDocument(entries).toJson(QJsonDocument::Compact);
    const auto answer = runtimeAnswer([&](std::uint8_t* out, std::uintptr_t capacity) {
        return kodosi_dosi_rows(runtimeBytes(input), runtimeSize(input), busy(), out, capacity);
    }, input.size());
    if (!answer)
        return result;

    QString shownDivider;
    const auto emitDivider = [&](qsizetype index) {
        const auto item = m_items.at(index).toMap();
        const auto previous = index > 0 ? m_items.at(index - 1) : QVariant {};
        const auto at = QDateTime::fromMSecsSinceEpoch(item.value(QStringLiteral("at")).toLongLong());
        const auto before = previous.isValid()
            ? QDateTime::fromMSecsSinceEpoch(previous.toMap().value(QStringLiteral("at")).toLongLong())
            : QDateTime {};
        if (!previous.isValid() || before.date() != at.date() || before.msecsTo(at) >= 3600 * 1000) {
            const auto label = DosiWords::day(at, now);
            if (label != shownDivider) {
                result.append(QVariantMap { { QStringLiteral("id"), QStringLiteral("divider.") + idOf(item) },
                    { QStringLiteral("kind"), QStringLiteral("divider") }, { QStringLiteral("label"), label } });
                shownDivider = label;
            }
        }
    };

    const auto rows = QJsonDocument::fromJson(*answer).array();
    for (const auto& value : rows) {
        const auto line = value.toObject();
        const auto kind = line.value(QStringLiteral("kind")).toString();
        // Qt keeps message actions in its context menu, without a separate footer.
        if (kind == QStringLiteral("footer"))
            continue;
        const auto start = line.value(QStringLiteral("start")).toInteger(-1);
        const bool starts = start >= 0;
        if (starts)
            emitDivider(start);
        const auto indices = line.value(QStringLiteral("items")).toArray();
        if (kind == QStringLiteral("work")) {
            result.append(workRow(indices, line.value(QStringLiteral("work")).toObject(), starts));
        } else {
            const auto index = indices.first().toInteger();
            auto entry = row(m_items.at(index).toMap(), starts, files.value(index));
            if (indices.size() > 1) {
                auto outputs = entry.value(QStringLiteral("outputs")).toStringList();
                for (qsizetype i = 1; i < indices.size(); ++i) {
                    const auto content = bodyOf(m_items.at(indices.at(i).toInteger()));
                    const auto output = content.value(QStringLiteral("output")).toString();
                    if (!output.isEmpty())
                        outputs.append(output);
                }
                entry.insert(QStringLiteral("outputs"), outputs);
            }
            result.append(entry);
        }
    }
    return result;
}

void DosiModel::rebuild(bool alwaysNotify)
{
    auto nextRows = buildRows(QDateTime::currentDateTime());
    QVariantMap nextQuestions;
    for (const auto& item : std::as_const(m_items)) {
        const auto content = bodyOf(item);
        if (!openQuestion(content))
            continue;
        const auto session = terminalId(content.value(QStringLiteral("terminal")).toString());
        if (session.isEmpty())
            continue;
        nextQuestions.insert(session, QVariantMap { { QStringLiteral("item"), idOf(item) },
            { QStringLiteral("question"), content.value(QStringLiteral("question")).toString() },
            { QStringLiteral("options"), content.value(QStringLiteral("options")).toStringList() },
            { QStringLiteral("multiple"), content.value(QStringLiteral("multiple")).toBool() } });
    }
    const auto& desktop = m_workspace.m_desktop;
    const auto nextSeen = desktop.dosiOpen() && desktop.sidebarOpen() && !m_items.isEmpty()
        ? turnOf(m_items.last())
        : m_seenTurn;
    if (!alwaysNotify && nextRows == m_rows && nextQuestions == m_terminalQuestions && nextSeen == m_seenTurn)
        return;
    m_rows = std::move(nextRows);
    showRows();
    m_terminalQuestions = std::move(nextQuestions);
    m_seenTurn = nextSeen;
    emit changed();
}

void DosiModel::refreshSeen()
{
    const auto& desktop = m_workspace.m_desktop;
    if (!desktop.dosiOpen() || !desktop.sidebarOpen() || m_items.isEmpty() || m_seenTurn == turnOf(m_items.last()))
        return;
    m_seenTurn = turnOf(m_items.last());
    emit changed();
}

void DosiModel::reset()
{
    ++m_draftVersion;
    m_sending.reset();
    m_pending.clear();
    m_files.clear();
    m_returned.clear();
    m_draft.clear();
    m_snapshot = {};
    m_items.clear();
    m_rows.clear();
    showRows();
    m_terminalQuestions.clear();
    m_touches.clear();
    m_touched.clear();
    m_instructions.clear();
    m_memory.clear();
    m_seenTurn.clear();
    m_primed = false;
    m_earlier = false;
    m_loadingEarlier = false;
    emit draftChanged();
    emit changed();
    emit touchesChanged();
}

}
