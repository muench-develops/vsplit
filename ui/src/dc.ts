/** Result line of "Gleichanteil entfernen", naming the copy `stem_dc` wrote. */
export const dcTitle = (written: string) => `Gleichanteil entfernt: ${written.split(/[\\/]/).pop() ?? written}`;
