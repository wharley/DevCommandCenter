/**
 * A waiting test's page, live: one picture asked for at a time and the next
 * once it is drawn, so a slow connection shows a late page and never a queue
 * of old ones. What the person does goes in order, joined while a send is on
 * its way. The machine checks on every request that the test still waits.
 */
import {
	joinTouches,
	pagePath,
	type PageAnswer,
	type PageLook,
	type PagePicture,
	type PageTouch,
	type Size,
} from "@dcc/mobile-core";
import { useCallback, useEffect, useRef, useState } from "react";
import { AppState } from "react-native";
import { ApiError, type Backend } from "./types";

const RETRY_MS = 1_500;
/** A picture that never says it was drawn does not stop the page. */
const DRAWN_MS = 700;

export type PageProblem = "closed" | "offline";

export type TestPage = {
	look: Omit<PageLook, "picture"> | null;
	picture: PagePicture | null;
	problem: PageProblem | null;
	/** The test no longer waits for the person. */
	over: boolean;
	touch: (touch: PageTouch) => void;
	/** The last picture is on the screen. */
	drawn: () => void;
};

const wait = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

function isClosed(error: ApiError): boolean {
	return (error.body as { error?: { code?: string } } | null)?.error?.code === "page_closed";
}

export function useTestPage(
	backend: Backend,
	sessionId: string,
	testId: string,
	size: Size | null,
	onAnswer: (answer: PageAnswer) => void,
): TestPage {
	const [look, setLook] = useState<TestPage["look"]>(null);
	const [picture, setPicture] = useState<PagePicture | null>(null);
	const [problem, setProblem] = useState<PageProblem | null>(null);
	const [over, setOver] = useState(false);
	const [active, setActive] = useState(AppState.currentState !== "background");
	const drawing = useRef<(() => void) | null>(null);
	const waiting = useRef<PageTouch[]>([]);
	const sending = useRef(false);
	const answered = useRef(onAnswer);
	answered.current = onAnswer;

	useEffect(() => {
		const subscription = AppState.addEventListener("change", (state) => setActive(state !== "background"));
		return () => subscription.remove();
	}, []);

	// So the machine knows this screen from another phone's.
	const [screen] = useState(() => Math.random().toString(36).slice(2));
	const width = size?.width ?? 0;
	const height = size?.height ?? 0;
	useEffect(() => {
		if (!active || over || width === 0 || height === 0) return;
		let gone = false;
		const follow = async () => {
			let after = 0;
			while (!gone) {
				try {
					const now = await backend.request<PageLook>("GET", pagePath(sessionId, testId, { after, screen, size: { width, height } }));
					if (gone) return;
					after = now.rev;
					setLook(now);
					setProblem(null);
					if (now.picture) {
						const drawn = new Promise<void>((resolve) => {
							drawing.current = resolve;
						});
						setPicture(now.picture);
						await Promise.race([drawn, wait(DRAWN_MS)]);
					}
				} catch (error) {
					if (gone) return;
					if (error instanceof ApiError && error.status === 409 && !isClosed(error)) {
						setOver(true);
						return;
					}
					setProblem(error instanceof ApiError && error.status === 409 ? "closed" : "offline");
					await wait(RETRY_MS);
				}
			}
		};
		void follow();
		return () => {
			gone = true;
		};
	}, [backend, sessionId, testId, screen, width, height, active, over]);

	// The page has its own size back as soon as the person leaves it.
	useEffect(
		() => () => {
			void backend.request("DELETE", pagePath(sessionId, testId)).catch(() => {});
		},
		[backend, sessionId, testId],
	);

	const touch = useCallback(
		(next: PageTouch) => {
			waiting.current = joinTouches(waiting.current, next);
			if (sending.current) return;
			sending.current = true;
			const send = async () => {
				while (waiting.current.length > 0) {
					const touches = waiting.current;
					waiting.current = [];
					try {
						answered.current(await backend.request<PageAnswer>("POST", pagePath(sessionId, testId), { touches }));
					} catch (error) {
						// Not sent again: the page may have moved on since.
						waiting.current = [];
						if (!(error instanceof ApiError)) setProblem("offline");
					}
				}
				sending.current = false;
			};
			void send();
		},
		[backend, sessionId, testId],
	);
	const drawn = useCallback(() => {
		drawing.current?.();
		drawing.current = null;
	}, []);

	return { look, picture, problem, over, touch, drawn };
}
