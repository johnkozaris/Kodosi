#include "presentation/settings/AppearanceModel.hpp"

#include "presentation/settings/DesktopSettings.hpp"

#include <QAccessibilityHints>
#include <QFontDatabase>
#include <QGuiApplication>
#include <QStyleHints>

using namespace Qt::StringLiterals;

namespace kodosi {

AppearanceModel::AppearanceModel(DesktopSettings& settings)
    : m_settings(settings)
    , m_systemFont(QGuiApplication::font())
    , m_kodosiFamily(loadFont(u":/kodosi/fonts/KodosiNF-Regular.otf"_s))
{
    for (const auto* weight : { "Medium", "SemiBold", "Bold", "Heavy" })
        m_initialsFamily = loadFont(u":/kodosi/fonts/KodosiNF-%1.otf"_s.arg(QLatin1StringView(weight)));
    auto* hints = QGuiApplication::styleHints();
    connect(&settings, &DesktopSettings::changed, this, &AppearanceModel::follow);
    connect(hints, &QStyleHints::colorSchemeChanged, this, &AppearanceModel::changed);
    connect(hints->accessibility(), &QAccessibilityHints::motionPreferenceChanged, this, &AppearanceModel::changed);
    follow();
}

void AppearanceModel::follow()
{
    const auto appearance = m_settings.appearance();
    QGuiApplication::styleHints()->setColorScheme(appearance == "dark"_L1 ? Qt::ColorScheme::Dark
            : appearance == "light"_L1                                    ? Qt::ColorScheme::Light
                                                                          : Qt::ColorScheme::Unknown);
    auto font = m_systemFont;
    font.setFamily(fontFamily());
    QGuiApplication::setFont(font);
    emit changed();
}

bool AppearanceModel::dark() const
{
    const auto appearance = m_settings.appearance();
    return appearance == "dark"_L1
        || (appearance != "light"_L1 && QGuiApplication::styleHints()->colorScheme() == Qt::ColorScheme::Dark);
}

QString AppearanceModel::terminalLook() const
{
    return dark() || m_settings.keepsTerminalsDark() ? u"dark"_s : u"light"_s;
}

bool AppearanceModel::reduceMotion() const
{
    return systemReducesMotion() || m_settings.reducesMotion();
}

bool AppearanceModel::systemReducesMotion() const
{
    return QGuiApplication::styleHints()->accessibility()->motionPreference() == Qt::MotionPreference::ReducedMotion;
}

qreal AppearanceModel::textScale() const
{
    const auto size = m_settings.textSize();
    return size == "small"_L1 ? 0.92 : size == "large"_L1 ? 1.08 : size == "larger"_L1 ? 1.16 : 1;
}

QString AppearanceModel::fontFamily() const
{
    return m_settings.appFont() == "kodosi"_L1 && !m_kodosiFamily.isEmpty() ? m_kodosiFamily : m_systemFont.family();
}

namespace {
quint64 stableHash(const QString& key)
{
    quint64 hash = 0xCBF29CE484222325ULL;
    for (const auto byte : key.toUtf8())
        hash = (hash ^ quint8(byte)) * 0x00000100000001B3ULL;
    return hash;
}
}

int AppearanceModel::stableIndex(const QString& key, int count)
{
    return int(stableHash(key) % quint64(count));
}

int AppearanceModel::stableBits(const QString& key)
{
    return int(stableHash(key) & 0xFFFF);
}

QString AppearanceModel::loadFont(const QString& path)
{
    const auto families = QFontDatabase::applicationFontFamilies(QFontDatabase::addApplicationFont(path));
    if (families.isEmpty())
        qWarning().noquote() << "The app could not load the font" << path;
    return families.value(0);
}

}
