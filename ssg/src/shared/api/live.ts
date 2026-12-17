import { createContext, useCallback, useContext, useEffect, useState } from 'react'

type Topic = 'setup' | 'transfer'
type Target = { instance: string; id?: string }
type Topics = Partial<Record<Topic, Target>>

export function useLiveSession() {
  const [online, setOnline] = useState(false)
  const [topics, setTopics] = useState<Topics>({})
  const subscribe = useCallback((topic: Topic, target: Target) => {
    setTopics(previous => ({ ...previous, [topic]: target }))
    return () => setTopics(previous => previous[topic] === target ? { ...previous, [topic]: undefined } : previous)
  }, [])
  return { online, setOnline, topics, subscribe }
}

export const LiveContext = createContext<ReturnType<typeof useLiveSession> | null>(null)

export function useLive() {
  return useContext(LiveContext)?.online ?? false
}

export function useLiveTopic(topic: Topic, instance: string, id?: string | null) {
  const session = useContext(LiveContext)
  const subscribe = session?.subscribe
  useEffect(() => {
    if (instance && id !== null) return subscribe?.(topic, { instance, id })
  }, [subscribe, topic, instance, id])
  return session?.online ?? false
}
