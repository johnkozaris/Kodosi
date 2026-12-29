#include "presentation/Link.hpp"
#include "runtime/RuntimeCall.hpp"

#include <kodosi_runtime.h>

#include <QByteArray>
#include <QCoreApplication>
#include <QDesktopServices>
#include <QFileInfo>
#include <QJsonObject>
#include <QJsonValue>
#include <QMimeDatabase>
#include <QSet>
#include <QStringList>

#include <algorithm>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {

bool runsCode(const QFileInfo& target)
{
    static const QSet<QString> suffixes {
        u"appimage"_s, u"bash"_s, u"csh"_s,
        u"deb"_s, u"desktop"_s, u"fish"_s,
        u"flatpakref"_s, u"jar"_s, u"ksh"_s,
        u"pl"_s, u"py"_s, u"rb"_s,
        u"rpm"_s, u"run"_s, u"sh"_s,
        u"snap"_s, u"zsh"_s,
        u"application"_s, u"appref-ms"_s, u"bat"_s,
        u"chm"_s, u"cmd"_s, u"com"_s,
        u"cpl"_s, u"exe"_s, u"hta"_s,
        u"inf"_s, u"js"_s, u"jse"_s,
        u"lnk"_s, u"msc"_s, u"msi"_s,
        u"msp"_s, u"pif"_s, u"ps1"_s,
        u"psm1"_s, u"reg"_s, u"scf"_s,
        u"scr"_s, u"url"_s, u"vbe"_s,
        u"vbs"_s, u"wsf"_s, u"wsh"_s,
    };
    static const QStringList types {
        u"application/x-executable"_s,
        u"application/x-pie-executable"_s,
        u"application/x-sharedlib"_s,
        u"application/x-shellscript"_s,
        u"application/x-desktop"_s,
        u"application/x-ms-dos-executable"_s,
        u"application/x-msdownload"_s,
        u"application/x-msi"_s,
        u"application/vnd.appimage"_s,
        u"application/x-java-archive"_s,
    };
    if (suffixes.contains(target.suffix().toLower())) {
        return true;
    }
    if (target.isDir()) {
        return false;
    }
#ifndef Q_OS_WIN
    if (target.isExecutable()) {
        return true;
    }
#endif
    const auto type = QMimeDatabase().mimeTypeForFile(target);
    return std::ranges::any_of(types, [&](const QString& name) { return type.inherits(name); });
}

QString linkText(const char* text)
{
    return QCoreApplication::translate("Link", text);
}

QString reason(const QString& refusal, const QString& place)
{
    if (refusal == "hiddenCharacters"_L1) {
        return linkText(QT_TRANSLATE_NOOP("Link", "The link has hidden characters that can change how it looks."));
    }
    if (refusal == "missingFile"_L1) {
        return linkText(QT_TRANSLATE_NOOP("Link", "The file or folder is not on this device."));
    }
    if (refusal == "program"_L1) {
        return linkText(QT_TRANSLATE_NOOP("Link", "Opening it could run a program."));
    }
    if (refusal == "fileElsewhere"_L1) {
        return linkText(QT_TRANSLATE_NOOP("Link", "The file is on %1.")).arg(place);
    }
    if (refusal == "addressElsewhere"_L1) {
        return linkText(QT_TRANSLATE_NOOP("Link", "The address is on %1.")).arg(place);
    }
    return linkText(QT_TRANSLATE_NOOP("Link", "The link is not a complete address."));
}

QJsonObject runtimeDecision(const QString& value, const QString& otherComputer)
{
    const auto link = value.toUtf8();
    const auto computer = otherComputer.toUtf8();
    const auto decision = runtimeAnswer([&](std::uint8_t* out, std::uintptr_t capacity) {
        return kodosi_link_decision(
            runtimeBytes(link), runtimeSize(link), runtimeBytes(computer), runtimeSize(computer), out, capacity);
    });
    return decision ? QJsonValue::fromJson(*decision).toObject() : QJsonObject {};
}

}

LinkDecision decideLink(const QString& value, const QString& otherComputer)
{
    const auto decided = runtimeDecision(value, otherComputer);
    const auto shown = decided.value(u"shown"_s).toString(value);
    const auto action = decided.value(u"action"_s).toString();
    const QUrl target(decided.value(u"target"_s).toString(), QUrl::StrictMode);
    if ((action == "open"_L1 || action == "ask"_L1) && target.isValid()) {
        if (action == "ask"_L1) {
            return {LinkDecision::Action::Ask, target, shown, {}};
        }
        if (target.isLocalFile() && runsCode(QFileInfo(target.toLocalFile()))) {
            return {LinkDecision::Action::Show, QUrl(), shown, reason(u"program"_s, {})};
        }
        return {LinkDecision::Action::Open, target, shown, {}};
    }
    const auto refusal = decided.value(u"refusal"_s).toString();
    return {
        refusal == "fileElsewhere"_L1 ? LinkDecision::Action::Show : LinkDecision::Action::Refuse,
        QUrl(),
        shown,
        reason(refusal, decided.value(u"place"_s).toString()),
    };
}

void Links::follow(const LinkDecision& decision, bool onCanvas)
{
    switch (decision.action) {
    case LinkDecision::Action::Open:
        if (!QDesktopServices::openUrl(decision.url))
            emit failed(tr("Kodosi could not open the link."));
        break;
    case LinkDecision::Action::Ask:
        emit asked(decision.url, decision.shown, onCanvas);
        break;
    case LinkDecision::Action::Show:
    case LinkDecision::Action::Refuse:
        emit refused(decision.shown, decision.reason);
        break;
    }
}

}
