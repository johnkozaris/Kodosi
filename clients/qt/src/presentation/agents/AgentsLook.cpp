#include "presentation/agents/AgentsLook.hpp"

namespace kodosi {
AgentsLook::AgentsLook(QObject* parent)
    : QObject(parent)
{
    connect(this, &AgentsLook::changed, this, &AgentsLook::tell);
}

AgentsLook::~AgentsLook()
{
    if (m_told)
        m_told->forget(this);
}

void AgentsLook::setLauncher(AgentLauncherModel* launcher)
{
    if (launcher == m_launcher)
        return;
    m_launcher = launcher;
    emit changed();
}

void AgentsLook::tell()
{
    const auto next = m_active ? m_launcher : nullptr;
    if (m_told && m_told != next)
        m_told->forget(this);
    m_told = next;
    if (next)
        next->look(this, { .models = m_models, .plan = m_plan, .usage = m_usage, .updates = m_updates });
}
}
