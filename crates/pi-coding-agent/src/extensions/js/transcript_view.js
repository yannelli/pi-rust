export function transcriptViews(runner) {
	return new Map(runner.extensions.flatMap(ext => [...(ext.transcriptViews ?? [])]));
}

export async function planTranscript(runner, request, skip) {
	const views = [...transcriptViews(runner)].filter(([id]) => !skip.includes(id));
	const ids = request.turns.map(turn => turn.id);
	const answers = await Promise.all(views.map(async ([view, handler]) => {
		let timer;
		try {
			const timeout = new Promise((_, reject) => {
				timer = setTimeout(() => reject(new Error("Transcript view timed out")), 2000);
			});
			// A view can mutate its request while other views are planning.
			const input = views.length > 1 ? structuredClone(request) : request;
			const plans = await Promise.race([handler.plan(input, runner.createContext()), timeout]);
			if (plans === undefined) return { view, plans: {} };
			if (plans === null || typeof plans !== "object" || Array.isArray(plans)) throw new TypeError("Expected transcript plans");
			const selected = {};
			for (const id of ids) {
				if (plans[id] != null) selected[id] = plans[id];
			}
			return { view, plans: selected };
		} catch (error) {
			return { view, error: String(error?.message ?? error) };
		} finally {
			clearTimeout(timer);
		}
	}));
	return { answers };
}

export async function transcriptAction(runner, owner, event) {
	const view = transcriptViews(runner).get(owner);
	if (view?.onAction) await view.onAction(event, runner.createContext());
}

export function createTranscriptView(state) {
	return definition => {
		state.removeTranscriptView?.();
		state.removeTranscriptView = undefined;
		if (state.dead || definition?.enabled === false) return;
		state.removeTranscriptView = state.pi.registerTranscriptView({
			async plan(request) {
				if (state.dead) return;
				const reply = await state.peer.request("render.transcript", request, { timeout: 2000 });
				if (reply == null || state.dead) return;
				if (!reply.plans) throw new TypeError("Expected transcript plans");
				return reply.plans;
			},
			onAction: definition?.actions === true ? event => {
				if (!state.dead) state.peer.notify("transcript.action", event);
			} : undefined,
		});
	};
}
